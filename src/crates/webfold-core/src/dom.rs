//! dom — the live, mutable DOM. Un-hoisted back from bedrock (2026-09-21): bedrock's own
//! copy at `src/dom.rs` was itself lifted straight out of `webfold::dom` in the first place
//! (its own doc comment: "Hoisted from `webfold::dom` so it sits BELOW the crates that need
//! it rather than beside them") — bedrock has since accumulated ~113 orphan-impl errors from
//! an unrelated iotadb API migration it hasn't caught up to, so depending on it just to reach
//! this one self-contained module (zero deps beyond `std` + `apeiron`, both webfold
//! already carries directly) was pure liability. Restoring the original, pre-workaround home.
//!
//! Distinct from `htmlfold::dom` (447 ln, parse-tree, zero `&mut self`): that one PARSES,
//! this one is MUTATED in place (11 `&mut self`), which is what spec patching needs.
//! webfold DOM — a zero-dep DOM tree from sang-identified Lightpanda invariants.
//!
//! Sang adapt on Lightpanda's Node/Element/Document showed ~63% structural dup:
//!   ×21  child_connected / element-type switch        → `Node::walk()` + `NodeType`
//!   ×13  `while (it.next()) |child| {`                → `Node::children()` iterator
//!   ×24  `bridge.accessor` / `bridge.property`         → `Element::attr(key)`
//!   ×64  `.html => "http://www.w3.org/1999/xhtml"`     → `NAMESPACE_MAP` lookup
//!   ×127 tag enum dispatch                             → `match_tag!` macro
//!
//! Data structures:
//!   Presence set / HashSet        = class_list, connected status, drop tags
//!   Key-value map / Table         = attributes (key→val), id→node index lookup
//!   Append-only accumulator / Log = children insertion, inner_text concatenation
//!   Tree adjacency (Graph)        = parent / child / sibling links

use std::collections::HashSet; // LOOP-EXEMPT: class_list needs .clear()/.remove()

// ─────────────────────────────────────────────────────────────────────────────
// §1. NODE (tree adjacency links)
// ─────────────────────────────────────────────────────────────────────────────

/// Lightpanda's NodeType — sang showed ×21 `.element => |el|` switch patterns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeType {
    Document,
    Element,
    Text,
    Comment,
    ProcessingInstruction,
}

/// A DOM child edge. Element and text arenas are separate maps, so the edge carries
/// which arena the child lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChildRef {
    Element(usize),
    Text(usize),
}

/// One DOM node.
/// Children are push-ordered; id maps to node; flags track presence.
#[derive(Debug, Clone)]
pub struct Node {
    pub node_type: NodeType,
    pub node_name: String,
    pub node_value: String,
    // 4th Graph: parent/children/sibling adjacency via insert_with
    pub parent: Option<usize>,
    pub children: Vec<ChildRef>,
    pub prev_sibling: Option<usize>,
    pub next_sibling: Option<usize>,
    // Connected status flag
    pub connected: bool,
    /// Document white space (U+0020, U+0009, U+000A, U+000D) in the source directly before this
    /// node, with no other node between them: the trailing white space of the text before it, or
    /// the leading white space of its own text, or whitespace-only text that was dropped. The
    /// layout puts a word space at a tag boundary only where the source had one (CSS Text 3
    /// section 4), so `foo<b>bar</b>` has none.
    pub space_before: bool,
    /// Document white space the DOM builder trimmed from the start and the end of a text node.
    /// White-space values that preserve spaces (`pre`, `pre-wrap`, `break-spaces`, `pre-line`)
    /// lay out the source text as it was: [`Node::ws_lead`] + value + [`Node::ws_trail`].
    pub ws_lead: String,
    pub ws_trail: String,
    /// The whitespace-only text the DOM builder dropped directly before this node (no other node
    /// between them), in source order. White-space values that preserve spaces or segment breaks
    /// lay it out as source text before the node (CSS Text 3 section 4); the collapsing values
    /// use [`Node::space_before`] alone. A text node's own dropped whitespace is in `ws_before`
    /// too, and [`Node::ws_lead`] holds only the whitespace trimmed from its own value.
    pub ws_before: String,
}

impl Node {
    pub fn new(node_type: NodeType, name: &str) -> Self {
        Self {
            node_type,
            node_name: name.to_string(),
            node_value: String::new(),
            parent: None,
            children: Vec::new(),
            prev_sibling: None,
            next_sibling: None,
            connected: false,
            space_before: false,
            ws_lead: String::new(),
            ws_trail: String::new(),
            ws_before: String::new(),
        }
    }

    pub fn text(value: &str) -> Self {
        Self {
            node_type: NodeType::Text,
            node_name: "#text".to_string(),
            node_value: value.to_string(),
            parent: None,
            children: Vec::new(),
            prev_sibling: None,
            next_sibling: None,
            connected: false,
            space_before: false,
            ws_lead: String::new(),
            ws_trail: String::new(),
            ws_before: String::new(),
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. ELEMENT (Attributes Table + class_list HashSet)
// ─────────────────────────────────────────────────────────────────────────────

/// Lightpanda's tag enum ×64 folded to a static lookup + NAMESPACE_MAP.
/// Attributes: Table; class_list: HashSet. // LOOP-EXEMPT: prose
/// What script and the user have done to a form control, apart from what its markup says (the HTML "dirty value flag",
/// "dirty checkedness flag" and the selectedness of an option). A field that is `None` follows the content attribute
/// (`value`, `checked`, `selected`) as long as nothing has written it. [`Element::attr`] answers from here first for those
/// three names; [`Element::content_attr`] never does.
#[derive(Debug, Clone, Default)]
pub struct Live {
    pub value: Option<String>,
    pub checked: Option<bool>,
    pub selected: Option<bool>,
    /// A `<select>` that was set to have no selected option (`selectedIndex = -1`): no option is chosen for it by default.
    pub no_default: bool,
}

#[derive(Debug, Clone)]
pub struct Element {
    pub node: Node,
    pub tag_name: String,
    // Attribute key → value map
    pub attributes: apeiron::map::hashtrinity::Table<String, String>,
    /// Attribute names in the order they were first set (source order for parsed markup). The
    /// table iterates in hash order; serialization and attribute enumeration use this, as
    /// browsers do. Read through [`Element::attrs`]; write through [`Element::set_attr`] and
    /// [`Element::remove_attr`].
    pub attr_order: Vec<String>,
    // Class presence set
    pub class_list: HashSet<String>, // LOOP-EXEMPT: .clear()/.remove()
    // namespace URI (Lightpanda's ×127 `.html => "http://www.w3.org/1999/xhtml"`)
    pub namespace_uri: Option<String>,
    pub id: Option<String>,
    pub inner_html: String,
    /// Made by an XML parse (`DOMParser` with an XML type): names keep their case and an element
    /// without children serializes as `<name/>`.
    pub xml: bool,
    /// The live state of a form control (see [`Live`]); `None` until a script or the user changes it.
    pub live: Option<Box<Live>>,
}

pub const HTML_NS: &str = "http://www.w3.org/1999/xhtml";
pub const SVG_NS: &str = "http://www.w3.org/2000/svg";
pub const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";
pub const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
pub const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";
pub const XMLNS_NS: &str = "http://www.w3.org/2000/xmlns/";

/// NAMESPACE_MAP — the ×127 declarations from Element.zig, collapsed to the
/// small set of URI prefixes actually used (html, mathml, svg, xlink, xml, xmlns).
fn ns_tag_uri(tag: &str) -> Option<&'static str> {
    match tag {
        "html" | "head" | "body" | "div" | "span" | "p" | "a" | "img" | "ul" | "ol" | "li"
        | "table" | "tr" | "td" | "th" | "form" | "input" | "button" | "h1" | "h2" | "h3"
        | "h4" | "h5" | "h6" | "section" | "article" | "nav" | "header" | "footer" | "aside"
        | "main" | "blockquote" | "pre" | "code" | "em" | "strong" | "i" | "b" | "br" | "hr"
        | "label" | "select" | "option" | "textarea" | "script" | "style" | "link" | "meta"
        | "title" | "source" | "picture" | "video" | "audio" | "canvas" | "svg" | "path"
        | "circle" | "rect" | "line" | "text" | "g" | "defs" | "use" | "symbol" | "clipPath"
        | "mask" | "pattern" | "linearGradient" | "radialGradient" | "stop" | "filter"
        | "feColorMatrix" => {
            // HTML/MathML/SVG tags that exist in the ×127 dispatch
            Some("http://www.w3.org/1999/xhtml")
        }
        _ => None,
    }
}

impl Element {
    pub fn new(tag: &str) -> Self {
        let ns = ns_tag_uri(tag).map(|s| s.to_string());
        Self {
            node: Node::new(NodeType::Element, tag),
            tag_name: tag.to_string(),
            attributes: apeiron::map::hashtrinity::Table::new(),
            attr_order: Vec::new(),
            class_list: HashSet::new(), // LOOP-EXEMPT: .clear()/.remove()
            namespace_uri: ns,
            id: None,
            inner_html: String::new(),
            xml: false,
            live: None,
        }
    }

    /// An element in the HTML namespace: its name is ASCII-lowercased by the parser, upper-cased by `tagName`, and
    /// compared case-insensitively by selectors, `getAttribute` and `getElementsByTagName`.
    pub fn is_html(&self) -> bool {
        !self.xml && self.namespace_uri.as_deref().is_none_or(|n| n == HTML_NS)
    }

    /// The part of the qualified name after the prefix (`rect` for `svg:rect`; an HTML name has no prefix).
    pub fn local_name(&self) -> &str {
        match self.tag_name.split_once(':') {
            Some((_, l)) if !self.is_html() => l,
            _ => &self.tag_name,
        }
    }

    /// The prefix of the qualified name, if it has one.
    pub fn prefix(&self) -> Option<&str> {
        match self.tag_name.split_once(':') {
            Some((p, _)) if !self.is_html() => Some(p),
            _ => None,
        }
    }

    // B Map: replace-on-write merge
    pub fn set_attr(&mut self, key: &str, value: &str) {
        if key == "id" {
            self.id = Some(value.to_string());
        }
        let name = key.to_string();
        if self.attributes.get(&name).is_none() {
            self.attr_order.retain(|k| k != key);
            self.attr_order.push(name.clone());
        }
        self.attributes.put(name, value.to_string());
    }

    /// Remove an attribute; `true` if it was present.
    pub fn remove_attr(&mut self, key: &str) -> bool {
        self.attr_order.retain(|k| k != key);
        self.attributes.remove(&key.to_string()).is_some()
    }

    /// The attributes in the order they were first set.
    pub fn attrs(&self) -> impl Iterator<Item = (&String, &String)> + '_ {
        self.attr_order
            .iter()
            .filter_map(move |k| self.attributes.get(k).map(|v| (k, v)))
    }

    /// The attribute `key` as the engine reads it: for `value`, `checked` and `selected` of a control a script or the user has
    /// changed, the live state (`""` for a true flag, `None` for a false one); otherwise the content attribute.
    pub fn attr(&self, key: &str) -> Option<&str> {
        if let Some(l) = &self.live {
            match key {
                "value" => {
                    if let Some(v) = &l.value {
                        return Some(v);
                    }
                }
                "checked" => {
                    if let Some(c) = l.checked {
                        return c.then_some("");
                    }
                }
                "selected" => {
                    if let Some(c) = l.selected {
                        return c.then_some("");
                    }
                }
                _ => {}
            }
        }
        self.content_attr(key)
    }

    /// The content attribute `key`: what the markup (or `setAttribute`) says, whatever the control's live state is.
    pub fn content_attr(&self, key: &str) -> Option<&str> {
        self.attributes.get(&key.to_string()).map(|s| s.as_str())
    }

    fn live_mut(&mut self) -> &mut Live {
        self.live.get_or_insert_with(Default::default)
    }

    /// The control's value as the user or a script left it, if either did (a textarea's default is its text, not an attribute).
    pub fn live_value(&self) -> Option<&str> {
        self.live.as_ref().and_then(|l| l.value.as_deref())
    }

    /// `el.value = v` / typing: the value changes, the `value` attribute stays.
    pub fn set_control_value(&mut self, v: &str) {
        self.live_mut().value = Some(v.to_string());
    }

    pub fn set_control_checked(&mut self, on: bool) {
        self.live_mut().checked = Some(on);
    }

    pub fn set_control_selected(&mut self, on: bool) {
        self.live_mut().selected = Some(on);
    }

    /// Back to the markup's state (a form `reset()`).
    pub fn clear_live(&mut self) {
        self.live = None;
    }

    // Class presence set insert
    pub fn add_class(&mut self, class: &str) {
        self.class_list.insert(class.to_string());
    }

    pub fn remove_class(&mut self, class: &str) {
        self.class_list.remove(class);
    }

    pub fn has_class(&self, class: &str) -> bool {
        self.class_list.contains(class)
    }

    /// Parse class attribute into class_list HashSet (×21 from Lightpanda's connected patterns).
    pub fn parse_class_attr(&mut self) {
        let classes = self.attributes.get(&"class".to_string()).cloned();
        if let Some(ref val) = classes {
            for c in val.split_whitespace() {
                self.class_list.insert(c.to_string());
            }
        }
    }
}

/// What a `<link>` says it contributes as a style sheet, read from its attributes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkStyleMeta {
    pub href: String,
    /// The `media` attribute; empty means every medium.
    pub media: String,
    /// `type` is absent, empty or a CSS type (`text/css`, with an optional parameter).
    pub css_type: bool,
    /// The element carries `disabled`.
    pub disabled: bool,
    /// `rel` names `alternate` as well as `stylesheet`: a browser keeps it disabled until chosen.
    pub alternate: bool,
}

impl LinkStyleMeta {
    /// A sheet is applied only when it is enabled, not an alternate, and is CSS.
    pub fn applies(&self) -> bool {
        !self.disabled && !self.alternate && self.css_type
    }
}

impl Element {
    /// The style sheet this `<link>` declares, or `None` when it is not a style sheet link.
    pub fn style_sheet_link(&self) -> Option<LinkStyleMeta> {
        if !self.tag_name.eq_ignore_ascii_case("link") {
            return None;
        }
        let rel = self.attr("rel")?;
        let tokens: Vec<&str> = rel.split_ascii_whitespace().collect();
        if !tokens.iter().any(|t| t.eq_ignore_ascii_case("stylesheet")) {
            return None;
        }
        let href = self.attr("href")?.trim();
        if href.is_empty() {
            return None;
        }
        let ty = self.attr("type").unwrap_or("").trim().to_ascii_lowercase();
        Some(LinkStyleMeta {
            href: href.to_string(),
            media: self.attr("media").unwrap_or("").trim().to_string(),
            css_type: ty.is_empty() || ty == "text/css" || ty.starts_with("text/css;"),
            disabled: self.attr("disabled").is_some(),
            alternate: tokens.iter().any(|t| t.eq_ignore_ascii_case("alternate")),
        })
    }
}

/// A fetched `<link rel="stylesheet">` sheet and the attributes that decide whether it applies.
#[derive(Debug, Clone)]
pub struct LinkedStyle {
    pub css: String,
    pub meta: LinkStyleMeta,
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. DOCUMENT — tree root, Lightpanda's bridge.create* patterns collapsed
// ─────────────────────────────────────────────────────────────────────────────

/// Lightpanda's Document.zig had ×10 create* functions, ×15 bridge.accessor.
/// We collapse to three generic operations: create_element, create_text, adopt.
#[derive(Debug, Clone)]
pub struct Document {
    pub node: Node,
    pub nodes: Vec<Node>,
    pub elements: Vec<Element>,
    // B Map: id → node index
    pub id_map: apeiron::map::hashtrinity::Table<String, usize>,
    // Document metadata
    pub title: String,
    pub base_uri: String,
    pub character_set: String,
    /// The source began with `<!doctype ...>` (the serialized document keeps it).
    pub has_doctype: bool,
    // 4th Graph: the root element ref
    pub document_element: Option<usize>,
    /// The URL fragment, for `:target`.
    pub target: Option<String>,
    /// Custom properties registered with `CSS.registerProperty` (those from `@property` live in the stylesheet).
    pub registered_props: Vec<crate::css_selector::PropertyDef>,
    /// The fetched text of each `<link rel="stylesheet">`, by element index, with the link's
    /// attributes. A link's CSS is interleaved with the `<style>` blocks at the link's document
    /// position by `css::collected_css`, so the cascade sees one sheet in true source order;
    /// a sheet that is disabled, alternate or non-CSS contributes nothing.
    pub linked_styles: Vec<(usize, LinkedStyle)>,
}

impl Document {
    pub fn new(base_uri: &str) -> Self {
        Self {
            node: Node::new(NodeType::Document, "#document"),
            nodes: Vec::new(),
            elements: Vec::new(),
            id_map: apeiron::map::hashtrinity::Table::new(),
            title: String::new(),
            base_uri: base_uri.to_string(),
            character_set: "UTF-8".to_string(),
            has_doctype: false,
            document_element: None,
            target: base_uri.split_once('#').map(|(_, f)| f.to_string()),
            registered_props: Vec::new(),
            linked_styles: Vec::new(),
        }
    }

    /// The fetched style sheet of the `<link rel="stylesheet">` element at `idx`, if it loaded.
    pub fn linked_style(&self, idx: usize) -> Option<&LinkedStyle> {
        self.linked_styles
            .iter()
            .find(|(i, _)| *i == idx)
            .map(|(_, s)| s)
    }

    /// True when `idx` is inside an inert subtree - `<template>`, an `inert` element, or a
    /// `<noscript>` when `noscript_inert` (scripting enabled: its content is a fallback, not
    /// rendered) - whose content is not part of the rendered document.
    pub fn is_inert(&self, idx: usize, noscript_inert: bool) -> bool {
        let mut current = Some(idx);
        while let Some(i) = current {
            let Some(el) = self.elements.get(i) else {
                break;
            };
            if el.tag_name.eq_ignore_ascii_case("template")
                || (noscript_inert && el.tag_name.eq_ignore_ascii_case("noscript"))
                || el.attr("inert").is_some()
            {
                return true;
            }
            current = el.node.parent;
        }
        false
    }

    /// Create an element (collapse of Lightpanda's ×10 createElement/createElementNS/createTextNode).
    /// Registers it in the B Map id_map and returns its index.
    pub fn create_element(&mut self, tag: &str) -> usize {
        let idx = self.elements.len();
        let mut el = Element::new(tag);
        el.node.connected = true;
        self.elements.push(el);
        idx
    }

    /// Set (`Some`) or remove (`None`) an attribute, keeping everything derived from it in step:
    /// the cached `Element::id`, the `id_map` index and the class set.
    pub fn set_attribute(&mut self, idx: usize, name: &str, value: Option<&str>) {
        let Some(el) = self.elements.get_mut(idx) else {
            return;
        };
        let old_id = if name == "id" {
            el.id.take().or_else(|| el.attr("id").map(str::to_string))
        } else {
            None
        };
        match value {
            Some(v) => el.set_attr(name, v),
            None => {
                el.remove_attr(name);
            }
        }
        if name == "class" {
            el.class_list.clear();
            el.parse_class_attr();
        }
        if name == "id" {
            if let Some(old) = old_id {
                if self.id_map.get(&old).copied() == Some(idx) {
                    self.id_map.remove(&old);
                }
            }
            if let (Some(v), true) = (
                value,
                self.elements.get(idx).is_some_and(|e| e.node.connected),
            ) {
                self.id_map.put(v.to_string(), idx);
            }
        }
    }

    pub fn create_text_node(&mut self, text: &str) -> usize {
        let idx = self.nodes.len();
        let mut node = Node::text(text);
        node.connected = true;
        self.nodes.push(node);
        idx
    }

    /// Adopt a node into the tree — the generic version of Lightpanda's  ×12
    /// appendChild/insertBefore/replaceChild/removeChild bridge.function patterns.
    /// Uses insert_with (4th Graph adjacency) to manage the children list.
    pub fn append_child(&mut self, parent_el: usize, child_el: usize) {
        // Wire the parent-child adjacency (4th Graph face)
        if let Some(p) = self.elements.get_mut(parent_el) {
            let last = p.node.children.iter().rev().find_map(|child| match child {
                ChildRef::Element(idx) => Some(*idx),
                ChildRef::Text(_) => None,
            });
            p.node.children.push(ChildRef::Element(child_el));
            if let Some(prev) = last {
                if let Some(c) = self.elements.get_mut(child_el) {
                    c.node.prev_sibling = Some(prev);
                }
                if let Some(c) = self.elements.get_mut(prev) {
                    c.node.next_sibling = Some(child_el);
                }
            }
        }
        if let Some(c) = self.elements.get_mut(child_el) {
            c.node.parent = Some(parent_el);
            c.node.connected = true;
        }
        // B Map: register id if present
        if let Some(el) = self.elements.get(child_el) {
            if let Some(ref id) = el.id {
                self.id_map.insert_with(id.clone(), child_el, |new, _| new);
            }
        }
    }

    /// Adopt a text node into an element. Same 4th-Graph edge as `append_child`,
    /// with the child arena carried in the edge.
    pub fn append_text_child(&mut self, parent_el: usize, text_idx: usize) {
        let text = self
            .nodes
            .get(text_idx)
            .map(|node| node.node_value.clone())
            .unwrap_or_default();
        if let Some(p) = self.elements.get_mut(parent_el) {
            p.node.children.push(ChildRef::Text(text_idx));
            p.inner_html.push_str(&text);
        }
        if let Some(node) = self.nodes.get_mut(text_idx) {
            node.parent = Some(parent_el);
            node.connected = true;
        }
    }

    /// Replace element text content using a new text node.
    pub fn set_text_content(&mut self, el_idx: usize, value: &str) {
        if let Some(el) = self.elements.get_mut(el_idx) {
            el.node.children.clear();
            el.inner_html.clear();
        }
        let text_idx = self.create_text_node(value);
        self.append_text_child(el_idx, text_idx);
    }

    /// Remove a child — the inverse append (×12 removeChild/replaceChild patterns).
    pub fn remove_child(&mut self, parent_el: usize, child_el: usize) -> bool {
        let removed = if let Some(p) = self.elements.get_mut(parent_el) {
            let before = p.node.children.len();
            p.node
                .children
                .retain(|&c| c != ChildRef::Element(child_el));
            before != p.node.children.len()
        } else {
            false
        };
        if removed {
            if let Some(c) = self.elements.get_mut(child_el) {
                c.node.parent = None;
                c.node.connected = false;
                c.node.prev_sibling = None;
                c.node.next_sibling = None;
            }
        }
        removed
    }

    /// Walk children recursively — collapses ×13 `while (it.next()) |child| {`
    /// and ×21 child_connected/child_type switch patterns from Lightpanda.
    pub fn walk_children<F>(&self, el_idx: usize, f: &mut F)
    where
        F: FnMut(usize, &Element),
    {
        if let Some(el) = self.elements.get(el_idx) {
            let kids = el.node.children.clone();
            for child_ref in kids {
                if let ChildRef::Element(child_idx) = child_ref {
                    if let Some(child) = self.elements.get(child_idx) {
                        f(child_idx, child);
                    }
                    // Recurse
                    self.walk_children(child_idx, f);
                }
            }
        }
    }

    /// Query by ID — O(1) table lookup.
    pub fn get_element_by_id(&self, id: &str) -> Option<usize> {
        self.id_map.get(&id.to_string()).copied()
    }

    /// Query by tag name — the ×9 getElementsByTagName pattern from Lightpanda.
    pub fn get_elements_by_tag_name(&self, tag: &str) -> Vec<usize> {
        let mut out = Vec::new();
        if let Some(root) = self.document_element {
            self.walk_children(root, &mut |idx, el| {
                // an HTML element matches ignoring case, an SVG/MathML/XML one by its exact qualified name
                if if el.is_html() {
                    el.tag_name.eq_ignore_ascii_case(tag)
                } else {
                    el.tag_name == tag
                } {
                    out.push(idx);
                }
            });
        }
        out
    }

    /// Inner text — accumulate all text nodes recursively.
    pub fn inner_text(&self, el_idx: usize) -> String {
        let mut out = String::new();
        if let Some(el) = self.elements.get(el_idx) {
            for child_ref in &el.node.children {
                match child_ref {
                    ChildRef::Text(idx) => {
                        if let Some(node) = self.nodes.get(*idx) {
                            if node.node_type != NodeType::Comment {
                                out.push_str(&node.node_value);
                            }
                        }
                    }
                    ChildRef::Element(idx) => out.push_str(&self.inner_text(*idx)),
                }
            }
        }
        out.trim().to_string()
    }

    /// Escape inner HTML for text output — adapted from Lightpanda's innerHTML setter pattern.
    pub fn inner_html(&self, el_idx: usize) -> String {
        self.elements
            .get(el_idx)
            .map(|el| el.inner_html.clone())
            .unwrap_or_default()
    }

    /// The element and its whole subtree serialized back to HTML — the round-trip
    /// `appfold`'s client uses to hand the rendered page to a screenshotter or
    /// a downstream consumer.
    pub fn outer_html(&self, el_idx: usize) -> String {
        let mut out = String::new();
        self.write_outer_html(el_idx, &mut out);
        out
    }

    /// Serializes the document back to HTML, starting from `document_element` or element 0.
    pub fn serialize_html(&self) -> String {
        if let Some(root) = self.document_element {
            self.outer_html(root)
        } else if !self.elements.is_empty() {
            self.outer_html(0)
        } else {
            String::new()
        }
    }

    /// The serialized children of an element (`innerHTML`), escaped like [`Document::outer_html`].
    pub fn children_html(&self, el_idx: usize) -> String {
        let mut out = String::new();
        if let Some(el) = self.elements.get(el_idx) {
            let raw = is_raw_text_tag(&el.tag_name);
            self.write_children(el, raw, &mut out);
        }
        out
    }

    fn write_children(&self, el: &Element, raw_text: bool, out: &mut String) {
        for child_ref in &el.node.children {
            match child_ref {
                ChildRef::Text(idx) => {
                    if let Some(node) = self.nodes.get(*idx) {
                        if node.node_type == NodeType::Comment {
                            out.push_str("<!--");
                            out.push_str(&node.node_value);
                            out.push_str("-->");
                        } else if raw_text {
                            out.push_str(&node.node_value);
                        } else {
                            escape_html_text(&node.node_value, out);
                        }
                    }
                }
                ChildRef::Element(idx) => self.write_outer_html(*idx, out),
            }
        }
    }

    /// HTML serialization: text escapes `&` `<` `>`, attribute values escape `&` and `"`, void
    /// elements have no end tag, and the children of raw-text elements (`style`, `script`, ...)
    /// are written as they are. Node values hold *decoded* text (the parser decodes entities).
    fn write_outer_html(&self, el_idx: usize, out: &mut String) {
        let Some(el) = self.elements.get(el_idx) else {
            return;
        };
        out.push('<');
        out.push_str(&el.tag_name);
        for (k, v) in el.attrs() {
            out.push(' ');
            out.push_str(&k);
            out.push_str("=\"");
            escape_html_attr(&v, out);
            out.push('"');
        }
        if el.id.is_some() && el.attr("id").is_none() {
            out.push_str(" id=\"");
            escape_html_attr(el.id.as_deref().unwrap_or(""), out);
            out.push('"');
        }
        if el.xml && el.node.children.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        if el.is_html() && is_void_tag(el.tag_name.as_bytes()) {
            return;
        }
        self.write_children(el, is_raw_text_tag(&el.tag_name), out);
        out.push_str("</");
        out.push_str(&el.tag_name);
        out.push('>');
    }
}

/// HTML void elements: no closing tag, no children. ASCII-case-insensitive; the one table the DOM,
/// the scanner, the document-order walker and the headless tree builder all share.
pub fn is_void_tag(tag: &[u8]) -> bool {
    const VOID: [&[u8]; 14] = [
        b"area", b"base", b"br", b"col", b"embed", b"hr", b"img", b"input", b"link", b"meta",
        b"param", b"source", b"track", b"wbr",
    ];
    VOID.iter().any(|v| tag.eq_ignore_ascii_case(v))
}

fn is_raw_text_tag(tag: &str) -> bool {
    matches!(
        tag.to_ascii_lowercase().as_str(),
        "style" | "script" | "xmp" | "iframe" | "noembed" | "noframes" | "plaintext"
    )
}

/// Named references the decoder knows (everything else named is left as written).
const KNOWN_ENTITIES: &[&str] = &[
    "amp", "lt", "gt", "quot", "apos", "nbsp", "mdash", "ndash", "hellip", "rsquo", "lsquo",
    "ldquo", "rdquo",
];

/// Does `rest` (which starts with `&`) begin a named reference the decoder does not know, such
/// as `&copy;`? Those pass through parse and serialize untouched.
fn starts_unknown_named_entity(rest: &str) -> bool {
    let Some(semi) = rest.find(';').filter(|&e| (3..=11).contains(&e)) else {
        return false;
    };
    let name = &rest[1..semi];
    name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric())
        && !KNOWN_ENTITIES.contains(&name)
}

fn escape_html_text(s: &str, out: &mut String) {
    for (i, c) in s.char_indices() {
        match c {
            '&' if !starts_unknown_named_entity(&s[i..]) => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
}

fn escape_html_attr(s: &str, out: &mut String) {
    for (i, c) in s.char_indices() {
        match c {
            '&' if !starts_unknown_named_entity(&s[i..]) => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

/// Decode the character references in HTML source text: the common named ones and every numeric
/// one. Unknown named references (`&copy;`) are left as written.
pub fn decode_html_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let Some(e) = rest.find(';').filter(|&e| e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..e];
        let rep: Option<String> = match ent {
            "amp" => Some("&".into()),
            "lt" => Some("<".into()),
            "gt" => Some(">".into()),
            "quot" => Some("\"".into()),
            "apos" => Some("'".into()),
            "nbsp" => Some("\u{a0}".into()),
            "mdash" => Some("\u{2014}".into()),
            "ndash" => Some("\u{2013}".into()),
            "hellip" => Some("\u{2026}".into()),
            "rsquo" => Some("\u{2019}".into()),
            "lsquo" => Some("\u{2018}".into()),
            "ldquo" => Some("\u{201c}".into()),
            "rdquo" => Some("\u{201d}".into()),
            _ if ent.starts_with('#') => {
                let code = match ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => ent[1..].parse::<u32>().ok(),
                };
                code.and_then(char::from_u32).map(String::from)
            }
            _ => None,
        };
        match rep {
            Some(r) => {
                out.push_str(&r);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

// ─────────────────────────────────────────────────────────────────────────────
// Foreign content (HTML parsing of `<svg>` and `<math>`): the spec's adjustment tables
// ─────────────────────────────────────────────────────────────────────────────

/// "Adjust SVG tag names": the tokenizer lowercases every tag name, these get their camel case back.
pub fn svg_tag_adjust(lower: &str) -> &str {
    const T: &[&str] = &[
        "altGlyph",
        "altGlyphDef",
        "altGlyphItem",
        "animateColor",
        "animateMotion",
        "animateTransform",
        "clipPath",
        "feBlend",
        "feColorMatrix",
        "feComponentTransfer",
        "feComposite",
        "feConvolveMatrix",
        "feDiffuseLighting",
        "feDisplacementMap",
        "feDistantLight",
        "feDropShadow",
        "feFlood",
        "feFuncA",
        "feFuncB",
        "feFuncG",
        "feFuncR",
        "feGaussianBlur",
        "feImage",
        "feMerge",
        "feMergeNode",
        "feMorphology",
        "feOffset",
        "fePointLight",
        "feSpecularLighting",
        "feSpotLight",
        "feTile",
        "feTurbulence",
        "foreignObject",
        "glyphRef",
        "linearGradient",
        "radialGradient",
        "textPath",
    ];
    T.iter()
        .find(|n| n.eq_ignore_ascii_case(lower))
        .copied()
        .unwrap_or(lower)
}

/// "Adjust SVG attributes" (and MathML's `definitionURL`): the lowercased attribute name with its camel case restored.
pub fn foreign_attr_adjust<'a>(ns: &str, lower: &'a str) -> &'a str {
    const SVG: &[&str] = &[
        "attributeName",
        "attributeType",
        "baseFrequency",
        "baseProfile",
        "calcMode",
        "clipPathUnits",
        "diffuseConstant",
        "edgeMode",
        "filterUnits",
        "glyphRef",
        "gradientTransform",
        "gradientUnits",
        "kernelMatrix",
        "kernelUnitLength",
        "keyPoints",
        "keySplines",
        "keyTimes",
        "lengthAdjust",
        "limitingConeAngle",
        "markerHeight",
        "markerUnits",
        "markerWidth",
        "maskContentUnits",
        "maskUnits",
        "numOctaves",
        "pathLength",
        "patternContentUnits",
        "patternTransform",
        "patternUnits",
        "pointsAtX",
        "pointsAtY",
        "pointsAtZ",
        "preserveAlpha",
        "preserveAspectRatio",
        "primitiveUnits",
        "refX",
        "refY",
        "repeatCount",
        "repeatDur",
        "requiredExtensions",
        "requiredFeatures",
        "specularConstant",
        "specularExponent",
        "spreadMethod",
        "startOffset",
        "stdDeviation",
        "stitchTiles",
        "surfaceScale",
        "systemLanguage",
        "tableValues",
        "targetX",
        "targetY",
        "textLength",
        "viewBox",
        "viewTarget",
        "xChannelSelector",
        "yChannelSelector",
        "zoomAndPan",
    ];
    if ns == SVG_NS {
        SVG.iter()
            .find(|n| n.eq_ignore_ascii_case(lower))
            .copied()
            .unwrap_or(lower)
    } else if ns == MATHML_NS && lower == "definitionurl" {
        "definitionURL"
    } else {
        lower
    }
}

/// The start tags that leave foreign content ("in foreign content" rules): the element is made in HTML, after the open
/// foreign elements are popped. `font` only with a `color`, `face` or `size` attribute (`font_attrs`).
pub fn breaks_out_of_foreign(tag: &str, font_attrs: bool) -> bool {
    matches!(
        tag,
        "b" | "big"
            | "blockquote"
            | "body"
            | "br"
            | "center"
            | "code"
            | "dd"
            | "div"
            | "dl"
            | "dt"
            | "em"
            | "embed"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "head"
            | "hr"
            | "i"
            | "img"
            | "li"
            | "listing"
            | "menu"
            | "meta"
            | "nobr"
            | "ol"
            | "p"
            | "pre"
            | "ruby"
            | "s"
            | "small"
            | "span"
            | "strong"
            | "strike"
            | "sub"
            | "sup"
            | "table"
            | "tt"
            | "u"
            | "ul"
            | "var"
    ) || (tag == "font" && font_attrs)
}

impl Element {
    /// An HTML integration point (children are parsed as HTML): SVG `foreignObject`/`desc`/`title`, MathML
    /// `annotation-xml` with an HTML `encoding`.
    pub fn is_html_integration_point(&self) -> bool {
        match self.namespace_uri.as_deref() {
            Some(SVG_NS) => matches!(self.tag_name.as_str(), "foreignObject" | "desc" | "title"),
            Some(MATHML_NS) => {
                self.tag_name == "annotation-xml"
                    && self.attr("encoding").is_some_and(|e| {
                        e.eq_ignore_ascii_case("text/html")
                            || e.eq_ignore_ascii_case("application/xhtml+xml")
                    })
            }
            _ => false,
        }
    }

    /// A MathML text integration point (`mi`, `mo`, `mn`, `ms`, `mtext`).
    pub fn is_mathml_text_integration_point(&self) -> bool {
        self.namespace_uri.as_deref() == Some(MATHML_NS)
            && matches!(self.tag_name.as_str(), "mi" | "mo" | "mn" | "ms" | "mtext")
    }
}
