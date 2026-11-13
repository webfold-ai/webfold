//! Host objects: `document`, `window`, elements, text nodes, styles and the small globals the
//! injected scripts touch. Everything reads and writes the engine's real document.

use super::eval::*;
use super::value::*;
use crate::cdp::dom::selector;
use crate::dom::{ChildRef, Document};
use crate::layout::ElementRect;
use std::rc::Rc;

const ELEMENT_METHODS: &[&str] = &[
    "show",
    "showModal",
    "close",
    "requestClose",
    "animate",
    "getAnimations",
    "computedStyleMap",
    "getAttributeNode",
    "getAttribute",
    "hasAttribute",
    "getAttributeNames",
    "hasAttributes",
    "setAttribute",
    "removeAttribute",
    "querySelector",
    "querySelectorAll",
    "getElementsByTagName",
    "getElementsByClassName",
    "matches",
    "closest",
    "contains",
    "getRootNode",
    "getBoundingClientRect",
    "getClientRects",
    "checkVisibility",
    "getAnimations",
    "submit",
    "requestSubmit",
    "reset",
    "focus",
    "blur",
    "select",
    "setSelectionRange",
    "scrollIntoView",
    "scrollIntoViewIfNeeded",
    "dispatchEvent",
    "toString",
    "click",
    "addEventListener",
    "removeEventListener",
    "remove",
    "appendChild",
    "insertBefore",
    "cloneNode",
    "setPointerCapture",
    "releasePointerCapture",
    "attachShadow",
    "getElementById",
    "removeChild",
    "replaceChild",
    "append",
    "prepend",
    "before",
    "after",
    "replaceWith",
    "insertAdjacentHTML",
    "insertAdjacentElement",
    "hasChildNodes",
    "toggleAttribute",
];
const DOCUMENT_METHODS: &[&str] = &[
    "open",
    "write",
    "writeln",
    "close",
    "startViewTransition",
    "getElementById",
    "querySelector",
    "querySelectorAll",
    "getElementsByTagName",
    "getElementsByClassName",
    "elementFromPoint",
    "elementsFromPoint",
    "hasFocus",
    "getSelection",
    "contains",
    "getRootNode",
    "addEventListener",
    "removeEventListener",
    "dispatchEvent",
    "createElement",
    "createElementNS",
    "createTextNode",
    "createDocumentFragment",
    "createComment",
    "createEvent",
    "createTreeWalker",
    "createNodeIterator",
    "createRange",
    "importNode",
    "adoptNode",
];
const TEXT_METHODS: &[&str] = &[
    "contains",
    "substringData",
    "appendData",
    "insertData",
    "deleteData",
    "replaceData",
    "splitText",
    "remove",
    "cloneNode",
    "normalize",
    "isEqualNode",
    "isSameNode",
    "addEventListener",
    "removeEventListener",
];

/// A property read that is not a data property: the bound method if `key` names one, otherwise
/// `undefined` (as in JavaScript), never a function that was not asked for.
fn method_or_undefined(this: &V, key: &str, methods: &[&str]) -> V {
    if methods.contains(&key) {
        V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key))))
    } else {
        V::Undef
    }
}

pub(super) fn arg(args: &[V], i: usize) -> V {
    args.get(i).cloned().unwrap_or(V::Undef)
}

const BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "br",
    "dd",
    "details",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "tr",
    "ul",
];

pub(super) fn camel_to_kebab(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

pub(super) fn text_content(doc: &Document, idx: usize) -> String {
    let mut out = String::new();
    if let Some(el) = doc.elements.get(idx) {
        for c in &el.node.children {
            match c {
                // the whitespace the parser kept apart from the values (between two elements, or around a text node's
                // own text) is text too: `textContent` has it, as the DOM does
                ChildRef::Text(t) => {
                    if let Some(n) = doc.nodes.get(*t) {
                        out.push_str(&n.ws_before);
                        out.push_str(&n.ws_lead);
                        out.push_str(&n.node_value);
                        out.push_str(&n.ws_trail);
                    }
                }
                ChildRef::Element(e) => {
                    if let Some(child) = doc.elements.get(*e) {
                        out.push_str(&child.node.ws_before);
                    }
                    out.push_str(&text_content(doc, *e));
                }
            }
        }
    }
    out
}

fn push_rendered_text(
    doc: &Document,
    sheet: &crate::css::Stylesheet,
    idx: usize,
    out: &mut String,
) {
    let Some(el) = doc.elements.get(idx) else {
        return;
    };
    let tag = el.tag_name.to_ascii_lowercase();
    if matches!(
        tag.as_str(),
        "script" | "style" | "template" | "head" | "title" | "noscript"
    ) || !crate::cdp::dom::generates_box(doc, idx)
    {
        return;
    }
    if crate::css::computed_style(doc, sheet, idx).display_none() {
        return;
    }
    let block = BLOCK_TAGS.contains(&tag.as_str());
    if block && !out.ends_with('\n') && !out.is_empty() {
        out.push('\n');
    }
    for c in &el.node.children {
        match c {
            ChildRef::Text(t) => {
                if let Some(n) = doc.nodes.get(*t) {
                    let mut prev_space =
                        out.ends_with(' ') || out.ends_with('\n') || out.is_empty();
                    for ch in n.node_value.chars() {
                        if ch.is_whitespace() {
                            if !prev_space {
                                out.push(' ');
                            }
                            prev_space = true;
                        } else {
                            out.push(ch);
                            prev_space = false;
                        }
                    }
                }
            }
            ChildRef::Element(e) => push_rendered_text(doc, sheet, *e, out),
        }
    }
    if block && !out.ends_with('\n') {
        out.push('\n');
    }
}

impl Interp<'_> {
    pub(super) fn with_doc<R>(&self, f: impl FnOnce(&Document) -> R) -> Option<R> {
        self.engine.with_document(self.env.page, f)
    }

    pub(super) fn mutate<R>(&mut self, f: impl FnOnce(&mut Document) -> R) -> Option<R> {
        self.layout = None;
        self.engine.with_document_mut(self.env.page, f)
    }

    pub(super) fn sheet_for(&self, doc: &Document) -> crate::css::Stylesheet {
        crate::css::collect_stylesheet(doc).with_media(self.env.media)
    }

    pub(super) fn layout(&mut self) -> &(Vec<ElementRect>, (i64, i64)) {
        if self.layout.is_none() {
            let (vw, vh) = self.env.viewport;
            let media = self.env.media;
            let computed = self
                .engine
                .with_document(self.env.page, |doc| {
                    let d = crate::cdp::emulation::with_media_applied(doc, &media);
                    crate::cdp::dom::rich_layout(&d, vw, vh)
                })
                .unwrap_or_default();
            self.layout = Some(computed);
        }
        self.layout.get_or_insert_with(Default::default)
    }

    pub(super) fn rect_of(&mut self, idx: usize) -> Option<ElementRect> {
        self.layout().0.iter().find(|r| r.el_idx == idx).copied()
    }

    pub(super) fn computed(&self, idx: usize) -> crate::css::ComputedStyle {
        let focused = self.engine.focused_element(self.env.page);
        self.with_doc(|doc| match focused {
            Some(f) => {
                let ms = crate::css::MatchState::forced(f, crate::css::StateSet::keyboard_focus());
                crate::css::computed_style_matching(doc, &self.sheet_for(doc), idx, &ms)
            }
            None => crate::css::computed_style(doc, &self.sheet_for(doc), idx),
        })
        .unwrap_or_default()
    }

    /// Chrome's notion of "visible" as Playwright uses it: a box with area, not hidden by style.
    pub(super) fn is_visible(&mut self, idx: usize) -> bool {
        let styled = self
            .with_doc(|doc| {
                if !crate::cdp::dom::generates_box(doc, idx) {
                    return false;
                }
                let sheet = self.sheet_for(doc);
                let resolver = crate::css::StyleResolver::new(doc, &sheet);
                let mut cur = Some(idx);
                while let Some(i) = cur {
                    if resolver.style(i).display_none() {
                        return false;
                    }
                    cur = doc.elements.get(i).and_then(|e| e.node.parent);
                }
                !resolver.style(idx).visibility_hidden()
            })
            .unwrap_or(false);
        styled && self.rect_of(idx).is_some_and(|r| r.w > 0 && r.h > 0)
    }

    pub(super) fn tag(&self, idx: usize) -> String {
        self.with_doc(|d| d.elements.get(idx).map(|e| e.tag_name.to_ascii_lowercase()))
            .flatten()
            .unwrap_or_default()
    }

    pub(super) fn attr(&self, idx: usize, name: &str) -> Option<String> {
        self.with_doc(|d| {
            d.elements
                .get(idx)
                .and_then(|e| e.attr(name).map(ToString::to_string))
        })
        .flatten()
    }

    pub(super) fn element_value(&self, idx: usize) -> String {
        let tag = self.tag(idx);
        self.with_doc(|d| match tag.as_str() {
            "select" => crate::engine::select_value(d, idx),
            "textarea" => d
                .elements
                .get(idx)
                .and_then(|e| e.attr("value").map(ToString::to_string))
                .unwrap_or_else(|| text_content(d, idx)),
            "option" => d
                .elements
                .get(idx)
                .and_then(|e| e.attr("value").map(ToString::to_string))
                .unwrap_or_else(|| text_content(d, idx).trim().to_string()),
            _ => d
                .elements
                .get(idx)
                .and_then(|e| e.attr("value").map(ToString::to_string))
                .unwrap_or_else(|| {
                    let ty = d
                        .elements
                        .get(idx)
                        .and_then(|e| e.attr("type"))
                        .unwrap_or("");
                    if matches!(ty, "checkbox" | "radio") {
                        "on".to_string()
                    } else {
                        String::new()
                    }
                }),
        })
        .unwrap_or_default()
    }

    pub(super) fn input_type(&self, idx: usize) -> String {
        self.attr(idx, "type")
            .unwrap_or_default()
            .to_ascii_lowercase()
    }

    /// An HTMLCollection of `items`: indexed, and by each element's `id` or `name` (`namedItem` and `item` are the array
    /// methods of a collection, see `COLLECTION`). A snapshot: it is taken again on each read of the property.
    pub(super) fn collection(&self, items: Vec<usize>) -> V {
        let coll = V::array(items.iter().map(|&i| self.elem(i)).collect());
        if let V::Obj(o) = &coll {
            o.flags.set(o.flags.get() | COLLECTION);
        }
        for &i in &items {
            for key in [self.attr(i, "id"), self.attr(i, "name")]
                .into_iter()
                .flatten()
            {
                let numeric = key.bytes().all(|b| b.is_ascii_digit());
                if !key.is_empty() && !numeric && key != "length" && coll.own(&key).is_none() {
                    coll.set_own(&key, self.elem(i));
                }
            }
        }
        coll
    }

    /// The control of form `form` that `key` names by its `id` or `name` (a form's named property).
    pub(super) fn named_control(&self, form: usize, key: &str) -> Option<usize> {
        self.with_doc(|d| {
            super::super::input::form_controls(d, form)
                .into_iter()
                .find(|&c| {
                    d.elements[c].attr("id") == Some(key) || d.elements[c].attr("name") == Some(key)
                })
        })
        .flatten()
    }

    /// A form's named property `key`: the control it names, if `tag` is a form and one has that `id` or `name`.
    fn named_form_control(&self, form: usize, tag: &str, key: &str) -> Option<V> {
        if tag != "form" {
            return None;
        }
        self.named_control(form, key).map(|c| self.elem(c))
    }

    pub(super) fn elem(&self, i: usize) -> V {
        V::host(Host::Element(i))
    }

    pub(super) fn node_ref(c: &ChildRef) -> V {
        match c {
            ChildRef::Element(e) => V::host(Host::Element(*e)),
            ChildRef::Text(t) => V::host(Host::TextNode(*t)),
        }
    }

    pub(super) fn child_nodes(&self, idx: usize) -> Vec<V> {
        self.with_doc(|d| {
            d.elements
                .get(idx)
                .map(|e| e.node.children.iter().map(Self::node_ref).collect())
        })
        .flatten()
        .unwrap_or_default()
    }

    pub(super) fn child_elements(&self, idx: usize) -> Vec<V> {
        self.with_doc(|d| {
            crate::cdp::dom::element_children(d, idx)
                .into_iter()
                .map(|i| V::host(Host::Element(i)))
                .collect()
        })
        .unwrap_or_default()
    }

    pub(super) fn parent_of(&self, idx: usize) -> Option<usize> {
        self.with_doc(|d| d.elements.get(idx).and_then(|e| e.node.parent))
            .flatten()
    }

    pub(super) fn sibling(&self, idx: usize, delta: i64, elements_only: bool) -> V {
        let Some(p) = self.parent_of(idx) else {
            return V::Null;
        };
        self.with_doc(|d| {
            let kids = &d.elements.get(p)?.node.children;
            let pos = kids.iter().position(|c| *c == ChildRef::Element(idx))? as i64;
            let mut i = pos + delta;
            while i >= 0 && (i as usize) < kids.len() {
                let c = &kids[i as usize];
                if !elements_only || matches!(c, ChildRef::Element(_)) {
                    return Some(Self::node_ref(c));
                }
                i += delta;
            }
            None
        })
        .flatten()
        .unwrap_or(V::Null)
    }

    pub(super) fn query(&mut self, root: Option<usize>, css: &str, all: bool) -> R<Vec<usize>> {
        let focused = self.engine.focused_element(self.env.page);
        let found = self
            .with_doc(|doc| selector::select_all(selector::Ctx { doc, focused }, root, css))
            .unwrap_or_else(|| Ok(Vec::new()));
        match found {
            Ok(mut v) => {
                if !all {
                    v.truncate(1);
                }
                Ok(v)
            }
            Err(e) => throw(
                self,
                "SyntaxError",
                &format!("'{css}' is not a valid selector: {}", e.0),
            ),
        }
    }

    pub(super) fn matches_css(&mut self, idx: usize, css: &str) -> R<bool> {
        let focused = self.engine.focused_element(self.env.page);
        let parsed = selector::parse(css);
        match parsed {
            Ok(list) => Ok(self
                .with_doc(|doc| list.matches(selector::Ctx { doc, focused }, idx))
                .unwrap_or(false)),
            Err(e) => throw(
                self,
                "SyntaxError",
                &format!("'{css}' is not a valid selector: {}", e.0),
            ),
        }
    }

    pub(super) fn is_connected(&self, idx: usize) -> bool {
        self.with_doc(|d| {
            let mut cur = Some(idx);
            while let Some(i) = cur {
                if d.document_element == Some(i) {
                    return true;
                }
                cur = d.elements.get(i).and_then(|e| e.node.parent);
            }
            false
        })
        .unwrap_or(false)
    }

    pub(super) fn rect_object(&mut self, idx: usize) -> V {
        let (sx, sy) = self.env.scroll;
        let r = self.rect_of(idx).filter(|_| {
            self.with_doc(|d| crate::cdp::dom::generates_box(d, idx))
                .unwrap_or(false)
        });
        let (x, y, w, h) = r.map_or((0, 0, 0, 0), |r| (r.x - sx, r.y - sy, r.w, r.h));
        rect_v(x, y, w, h)
    }

    pub(super) fn host_to_string(&mut self, h: &Host) -> String {
        if let Host::Remote(p, inner) = h {
            return self.remote_to_string(*p, inner);
        }
        match h {
            Host::Element(i) => {
                let tag = self.tag(*i);
                format!(
                    "[object HTML{}Element]",
                    tag.get(..1).unwrap_or("").to_ascii_uppercase() + tag.get(1..).unwrap_or("")
                )
            }
            Host::Document => "[object HTMLDocument]".into(),
            Host::Window => "[object Window]".into(),
            Host::Navigator => "[object Navigator]".into(),
            Host::ModelContext => "[object ModelContext]".into(),
            Host::TextNode(_) => "[object Text]".into(),
            Host::Location => self.env.url.clone(),
            Host::Storage(_) => "[object Storage]".into(),
            Host::Dataset(_) => "[object DOMStringMap]".into(),
            Host::Proto(g) => format!("[object {g}]"),
            Host::History => "[object History]".into(),
            Host::Performance => "[object Performance]".into(),
            Host::Global(g) => format!("function {g}() {{ [native code] }}"),
            _ => "[object Object]".into(),
        }
    }

    pub(super) fn host_iterate(&mut self, h: &Host) -> R<Vec<V>> {
        if let Host::Remote(p, inner) = h {
            return self.remote_iterate(*p, inner);
        }
        match h {
            Host::ClassList(i) => Ok(self
                .attr(*i, "class")
                .unwrap_or_default()
                .split_whitespace()
                .map(V::str)
                .collect()),
            Host::Element(i) => Ok(self.child_nodes(*i)),
            _ => self.type_error("host object is not iterable"),
        }
    }

    // ───────────────────────────── property reads ─────────────────────────────

    pub(super) fn host_get(&mut self, h: &Host, this: &V, key: &str) -> R {
        if let Host::Remote(p, inner) = h {
            return self.remote_get(*p, inner, key);
        }
        match h {
            Host::Element(i) => self.element_get(*i, this, key),
            Host::TextNode(t) => self.text_get(*t, this, key),
            Host::Document => self.document_get(this, key),
            Host::Window => self.window_get(this, key),
            Host::Navigator if key == "modelContext" => Ok(V::host(Host::ModelContext)),
            Host::Navigator => self.window_get(this, key),
            Host::ModelContext => Ok(V::Undef),
            Host::Style(i) if this.own("%computed").is_some() => {
                let cs = self.computed(*i);
                if key == "getPropertyValue" || key == "length" {
                    return Ok(if key == "length" {
                        V::Num(crate::css::initial::complete(&cs).len() as f64)
                    } else {
                        V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key))))
                    });
                }
                Ok(
                    crate::css::initial::value_of(&cs, &camel_to_kebab(key)).map_or_else(
                        || {
                            if key.chars().next().is_some_and(char::is_lowercase) {
                                V::str("")
                            } else {
                                V::Undef
                            }
                        },
                        |v| V::str(&v),
                    ),
                )
            }
            Host::Style(i) => {
                // `el.style` is the element's inline declarations
                if key == "getPropertyValue" {
                    return Ok(V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key)))));
                }
                if key == "length" {
                    return Ok(V::Num(self.inline_decls(*i).len() as f64));
                }
                if key == "cssText" {
                    return Ok(V::str(&self.attr(*i, "style").unwrap_or_default()));
                }
                let prop = camel_to_kebab(key);
                if let Some((_, v)) = self.inline_decls(*i).into_iter().find(|(k, _)| *k == prop) {
                    return Ok(V::str(&v));
                }
                Ok(if key.chars().next().is_some_and(char::is_lowercase) {
                    V::str("")
                } else {
                    V::Undef
                })
            }
            Host::ClassList(i) => {
                if key == "length" {
                    return Ok(V::Num(self.host_iterate(&Host::ClassList(*i))?.len() as f64));
                }
                if key == "value" {
                    return Ok(V::str(&self.attr(*i, "class").unwrap_or_default()));
                }
                Ok(V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key)))))
            }
            Host::Location => {
                let u = self.env.url.clone();
                let (scheme, rest) = u.split_once("://").unwrap_or(("", u.as_str()));
                let (authority, path_q) = match rest.find(['/', '?', '#']) {
                    Some(p) => (&rest[..p], &rest[p..]),
                    None => (rest, ""),
                };
                let (path_q, hash) = match path_q.split_once('#') {
                    Some((a, b)) => (a, format!("#{b}")),
                    None => (path_q, String::new()),
                };
                let (path, search) = match path_q.split_once('?') {
                    Some((a, b)) => (a, format!("?{b}")),
                    None => (path_q, String::new()),
                };
                let hostname = authority
                    .rsplit('@')
                    .next()
                    .unwrap_or("")
                    .split(':')
                    .next()
                    .unwrap_or("");
                Ok(match key {
                    "href" => V::str(&u),
                    "origin" => V::str(&format!("{scheme}://{authority}")),
                    "protocol" => V::str(&format!("{scheme}:")),
                    "host" => V::str(authority),
                    "hostname" => V::str(hostname),
                    "port" => V::str(
                        match authority.rsplit('@').next().unwrap_or("").split_once(':') {
                            Some((_, p)) => p,
                            None => "",
                        },
                    ),
                    "username" | "password" => V::str(""),
                    "pathname" => V::str(if path.is_empty() { "/" } else { path }),
                    "search" => V::str(&search),
                    "hash" => V::str(&hash),
                    "assign" | "replace" | "reload" | "toString" => {
                        V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key))))
                    }
                    _ => V::Undef,
                })
            }
            Host::Selection => Ok(match key {
                "rangeCount" => V::Num(0.0),
                "type" => V::str("None"),
                "isCollapsed" => V::Bool(true),
                _ => V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key)))),
            }),
            Host::Global(g)
                if matches!(*g, "Math" | "JSON") && key == super::objects::SYM_TO_STRING_TAG =>
            {
                Ok(V::str(g))
            }
            // a property the page assigned to a namespace or constructor (`Math.mine = ...`)
            Host::Global(_) if this.own(key).is_some() => Ok(this.own(key).unwrap_or(V::Undef)),
            Host::Global(g) => Ok(match (*g, key) {
                ("Math", k) if Self::math_constant(k).is_some() => {
                    V::Num(Self::math_constant(k).unwrap_or(0.0))
                }
                (n, "name" | "length")
                    if super::webobjs::TYPED.contains(&n)
                        || matches!(n, "ArrayBuffer" | "DataView" | "TypedArray") =>
                {
                    super::array_buffer::global_ctor_prop(n, key)
                }
                ("Intl", "NumberFormat") => V::host(Host::Global("Intl.NumberFormat")),
                ("Intl", "DateTimeFormat") => V::host(Host::Global("Intl.DateTimeFormat")),
                ("Intl", "Collator") => V::host(Host::Global("Intl.Collator")),
                ("Intl", "PluralRules") => V::host(Host::Global("Intl.PluralRules")),
                ("Intl", "RelativeTimeFormat") => V::host(Host::Global("Intl.RelativeTimeFormat")),
                ("Intl", "DurationFormat") => V::host(Host::Global("Intl.DurationFormat")),
                ("Intl", "ListFormat") => V::host(Host::Global("Intl.ListFormat")),
                ("Intl", "Segmenter") => V::host(Host::Global("Intl.Segmenter")),
                ("NodeFilter", k) => match k {
                    "FILTER_ACCEPT" => V::Num(1.0),
                    "FILTER_REJECT" => V::Num(2.0),
                    "FILTER_SKIP" => V::Num(3.0),
                    "SHOW_ALL" => V::Num(4_294_967_295.0),
                    "SHOW_ELEMENT" => V::Num(1.0),
                    "SHOW_TEXT" => V::Num(4.0),
                    "SHOW_COMMENT" => V::Num(128.0),
                    _ => V::Undef,
                },
                ("crypto", "subtle") => self.make_subtle(),
                (t, "BYTES_PER_ELEMENT") if super::webobjs::TYPED.contains(&t) => {
                    V::Num(super::bytes::Elem::from_name(t).map_or(0.0, |e| e.size() as f64))
                }
                ("Number", "MAX_SAFE_INTEGER") => V::Num(9_007_199_254_740_991.0),
                ("Number", "MIN_SAFE_INTEGER") => V::Num(-9_007_199_254_740_991.0),
                ("Number", "MAX_VALUE") => V::Num(f64::MAX),
                ("Number", "EPSILON") => V::Num(f64::EPSILON),
                ("Number", "POSITIVE_INFINITY") => V::Num(f64::INFINITY),
                ("Number", "NEGATIVE_INFINITY") => V::Num(f64::NEG_INFINITY),
                ("Node", "ELEMENT_NODE") => V::Num(1.0),
                ("Node", "TEXT_NODE") => V::Num(3.0),
                ("Node", "DOCUMENT_NODE") => V::Num(9.0),
                ("Node", "DOCUMENT_FRAGMENT_NODE") => V::Num(11.0),
                ("Number", "MIN_VALUE") => V::Num(5e-324),
                (g, "prototype") => self.intrinsic_proto(g),
                (g, "name") if super::protos::ctor_length(g).is_some() => V::str(g),
                (g, "length") if super::protos::ctor_length(g).is_some() => {
                    V::Num(super::protos::ctor_length(g).unwrap_or(0.0))
                }
                ("Symbol", k)
                    if matches!(
                        k,
                        "iterator"
                            | "asyncIterator"
                            | "toPrimitive"
                            | "toStringTag"
                            | "hasInstance"
                            | "species"
                            | "isConcatSpreadable"
                            | "unscopables"
                            | "match"
                            | "replace"
                            | "search"
                            | "split"
                    ) =>
                {
                    self.symbol_static(k, &[])?.unwrap_or(V::Undef)
                }
                _ => V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key)))),
            }),
            Host::Proto(g) => {
                if let Some(v) = self.get_chain(this, key, this)? {
                    return Ok(v);
                }
                let g = *g;
                if g == "Function" && matches!(key, "name" | "length") {
                    return Ok(if key == "name" {
                        V::str("")
                    } else {
                        V::Num(0.0)
                    });
                }
                Ok(match key {
                    "constructor" => self.intrinsic_ctor(g),
                    k if super::builtins::METHODS.contains(&k) => {
                        V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(k))))
                    }
                    _ => V::Undef,
                })
            }
            Host::Storage(local) => self.storage_get(*local, this, key),
            Host::Dataset(i) => Ok(self
                .attr(*i, &dataset_attr(key))
                .map_or(V::Undef, |v| V::str(&v))),
            Host::History => self.history_get(this, key),
            Host::Performance => Ok(match key {
                "now" => V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from("now")))),
                "timeOrigin" => V::Num(self.wall_ms() - self.w().now()),
                "timing" | "navigation" => V::object(vec![]),
                _ => V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key)))),
            }),
            Host::Remote(p, inner) => self.remote_get(*p, inner, key),
            Host::Console
            | Host::Injected
            | Host::InjectedUtils
            | Host::PuppeteerUtil
            | Host::HitInterceptor => self.special_get(h, this, key),
        }
    }

    pub(super) fn text_sibling(&self, t: usize, delta: i64) -> V {
        let Some(p) = self
            .with_doc(|d| d.nodes.get(t).and_then(|n| n.parent))
            .flatten()
        else {
            return V::Null;
        };
        self.with_doc(|d| {
            let kids = &d.elements.get(p)?.node.children;
            let pos = kids.iter().position(|c| *c == ChildRef::Text(t))? as i64;
            kids.get((pos + delta).max(-1) as usize)
                .filter(|_| pos + delta >= 0)
                .map(Self::node_ref)
        })
        .flatten()
        .unwrap_or(V::Null)
    }

    pub(super) fn text_get(&mut self, t: usize, this: &V, key: &str) -> R {
        let (value, parent) = self
            .with_doc(|d| d.nodes.get(t).map(|n| (n.node_value.clone(), n.parent)))
            .flatten()
            .unwrap_or_default();
        Ok(match key {
            "nodeType" => V::Num(3.0),
            "nodeName" => V::str("#text"),
            "nodeValue" | "textContent" | "data" | "wholeText" => V::str(&value),
            "parentElement" | "parentNode" => parent.map_or(V::Null, |p| self.elem(p)),
            "isConnected" => V::Bool(parent.is_some_and(|p| self.is_connected(p))),
            "ownerDocument" => V::host(Host::Document),
            "nextSibling" | "previousSibling" => {
                self.text_sibling(t, if key == "nextSibling" { 1 } else { -1 })
            }
            "firstChild" | "lastChild" => V::Null,
            "childNodes" => V::array(vec![]),
            "length" => V::Num(value.encode_utf16().count() as f64),
            _ => match self.get_expando(&super::world::Tgt::Element(usize::MAX - t), key) {
                Some(v) => v,
                None => method_or_undefined(this, key, TEXT_METHODS),
            },
        })
    }

    pub(super) fn document_get(&mut self, this: &V, key: &str) -> R {
        let root = self.with_doc(|d| d.document_element).flatten();
        let first_tag = |me: &Self, tag: &str| -> V {
            me.with_doc(|d| d.get_elements_by_tag_name(tag).first().copied())
                .flatten()
                .map_or(V::Null, |i| V::host(Host::Element(i)))
        };
        Ok(match key {
            "nodeType" => V::Num(9.0),
            "nodeName" => V::str("#document"),
            "parentNode" | "parentElement" | "previousSibling" | "nextSibling" => V::Null,
            "styleSheets" => self.document_style_sheets(),
            "implementation" => V::object(vec![("%impl", V::Bool(true))]),
            "adoptedStyleSheets" => self
                .get_expando(&super::world::Tgt::Document, key)
                .unwrap_or_else(|| V::array(vec![])),
            "documentElement" => root.map_or(V::Null, |i| self.elem(i)),
            "body" => first_tag(self, "body"),
            "head" => first_tag(self, "head"),
            "title" => {
                let t = self.with_doc(|d| {
                    d.get_elements_by_tag_name("title")
                        .first()
                        .map(|&i| text_content(d, i))
                        .unwrap_or_else(|| d.title.clone())
                });
                V::str(
                    t.unwrap_or_default()
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .as_str(),
                )
            }
            "readyState" => V::str(if self.engine.page_loading(self.env.page) {
                "loading"
            } else {
                "complete"
            }),
            "cookie" => match self.engine.evaluate_once(self.env.page, "document.cookie") {
                Ok(crate::substrate::Value::Str(c)) => V::str(&c),
                _ => V::str(""),
            },
            "URL" | "documentURI" | "baseURI" => V::str(&self.env.url),
            "location" => V::host(Host::Location),
            "defaultView" => V::host(Host::Window),
            "ownerDocument" => V::Null,
            "characterSet" | "charset" => V::str(
                &self
                    .with_doc(|d| d.character_set.clone())
                    .unwrap_or_else(|| "UTF-8".to_string()),
            ),
            "forms" => self.collection(
                self.with_doc(|d| d.get_elements_by_tag_name("form"))
                    .unwrap_or_default(),
            ),
            "images" => self.collection(
                self.with_doc(|d| d.get_elements_by_tag_name("img"))
                    .unwrap_or_default(),
            ),
            "scripts" => self.collection(
                self.with_doc(|d| d.get_elements_by_tag_name("script"))
                    .unwrap_or_default(),
            ),
            "links" | "anchors" => {
                let want_name = key == "anchors";
                self.collection(
                    self.with_doc(|d| {
                        let mut out = Vec::new();
                        for a in d
                            .get_elements_by_tag_name("a")
                            .into_iter()
                            .chain(d.get_elements_by_tag_name("area"))
                        {
                            let el = &d.elements[a];
                            let ok = if want_name {
                                el.attr("name").is_some()
                            } else {
                                el.attr("href").is_some()
                            };
                            if ok {
                                out.push(a);
                            }
                        }
                        // arena indices follow the document order
                        out.sort_unstable();
                        out
                    })
                    .unwrap_or_default(),
                )
            }
            "contentType" => V::str("text/html"),
            "compatMode" => V::str("CSS1Compat"),
            "hidden" => V::Bool(false),
            "visibilityState" => V::str("visible"),
            "isConnected" => V::Bool(true),
            "activeElement" => {
                let f = self.engine.focused_element(self.env.page);
                match f {
                    Some(i) => self.elem(i),
                    None => first_tag(self, "body"),
                }
            }
            "doctype" => self.doctype_node(),
            "childNodes" => {
                let mut v = Vec::new();
                if !matches!(self.doctype_node(), V::Null) {
                    v.push(self.doctype_node());
                }
                if let Some(r) = root {
                    v.push(self.elem(r));
                }
                V::array(v)
            }
            "fonts" => V::object(vec![("ready", V::Obj(Obj::new(Kind::Promise(V::Undef))))]),
            "scrollingElement" => root.map_or(V::Null, |i| self.elem(i)),
            "nodeValue" => V::Null,
            _ => method_or_undefined(this, key, DOCUMENT_METHODS),
        })
    }

    pub(super) fn doctype_node(&self) -> V {
        if self.with_doc(|d| d.has_doctype).unwrap_or(false) {
            V::object(vec![
                ("nodeType", V::Num(10.0)),
                ("name", V::str("html")),
                ("nodeName", V::str("html")),
            ])
        } else {
            V::Null
        }
    }

    pub(super) fn window_get(&mut self, this: &V, key: &str) -> R {
        let (vw, vh) = self.env.viewport;
        Ok(match key {
            "innerWidth" | "outerWidth" => V::Num(vw as f64),
            "innerHeight" | "outerHeight" => V::Num(vh as f64),
            "devicePixelRatio" => V::Num(self.env.device_scale_factor),
            "scrollX" | "pageXOffset" => V::Num(self.env.scroll.0 as f64),
            "scrollY" | "pageYOffset" => V::Num(self.env.scroll.1 as f64),
            "document" => V::host(Host::Document),
            "location" => V::host(Host::Location),
            "window" | "self" | "globalThis" => V::host(Host::Window),
            "isSecureContext" => V::Bool(self.env.url.starts_with("https://")),
            "userAgent" => V::str(&self.env.user_agent),
            "clipboard" => self.clipboard_object(),
            "serviceWorker" => self.sw_container(),
            "clients" => self.sw_clients(),
            "permissions" => {
                self.window_singleton("%permissions", || V::object(vec![("%perm", V::Bool(true))]))
            }
            "language" => V::str(&self.page_locale()),
            "languages" => {
                let l = self.page_locale();
                let base = l.split('-').next().unwrap_or("en").to_string();
                V::array(if base == l {
                    vec![V::str(&l)]
                } else {
                    vec![V::str(&l), V::str(&base)]
                })
            }
            "geolocation" => {
                self.window_singleton("%geolocation", || V::object(vec![("%geo", V::Bool(true))]))
            }
            "platform" => V::str("Linux x86_64"),
            "vendor" => V::str("Google Inc."),
            "hardwareConcurrency" => V::Num(8.0),
            "deviceMemory" => V::Num(8.0),
            "maxTouchPoints" => V::Num(
                self.engine
                    .page_env(self.env.page)
                    .map_or(0, |e| e.max_touch_points) as f64,
            ),
            "onLine" | "cookieEnabled" | "pdfViewerEnabled" => V::Bool(true),
            "webdriver" => V::Bool(false),
            "width" | "availWidth" => V::Num(vw as f64),
            "height" | "availHeight" => V::Num(vh as f64),
            "colorDepth" | "pixelDepth" => V::Num(24.0),
            "length" => V::Num(self.frame_windows().len() as f64),
            "frames" => V::host(Host::Window),
            "visualViewport" => V::object(vec![
                ("width", V::Num(vw as f64)),
                ("height", V::Num(vh as f64)),
                ("scale", V::Num(1.0)),
                ("offsetLeft", V::Num(0.0)),
                ("offsetTop", V::Num(0.0)),
                ("pageLeft", V::Num(self.env.scroll.0 as f64)),
                ("pageTop", V::Num(self.env.scroll.1 as f64)),
            ]),
            "parent" | "top" | "frameElement" => self.frame_relative(key),
            "opener" => V::Null,
            k if k.parse::<usize>().is_ok() => {
                let i: usize = k.parse().unwrap_or(0);
                match self.frame_windows().get(i) {
                    Some((_, child)) => Self::remote(*child, Host::Window),
                    None => V::Undef,
                }
            }
            "name" => V::str(""),
            "origin" => V::str(
                self.env
                    .url
                    .split('/')
                    .take(3)
                    .collect::<Vec<_>>()
                    .join("/")
                    .as_str(),
            ),
            "matchMedia"
            | "getComputedStyle"
            | "getSelection"
            | "eval"
            | "now"
            | "setTimeout"
            | "fetch"
            | "clearTimeout"
            | "requestAnimationFrame"
            | "cancelAnimationFrame"
            | "addEventListener"
            | "removeEventListener"
            | "dispatchEvent"
            | "skipWaiting"
            | "scrollTo"
            | "scrollBy"
            | "scroll"
            | "focus"
            | "blur" => V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key)))),
            "performance" | "navigator" | "history" | "screen" => this.clone(),
            "innerHTML" => V::Undef,
            name if self.global.lookup(name).is_some() => {
                self.global.lookup(name).unwrap_or(V::Undef)
            }
            name if super::builtins::GLOBALS.contains(&name) => {
                let g = super::builtins::GLOBALS
                    .iter()
                    .find(|g| **g == name)
                    .copied()
                    .unwrap_or("Object");
                self.intrinsic_ctor(g)
            }
            name if name.starts_with("on") && name.len() > 2 && !name.starts_with("__") => {
                self.handler_property(&super::world::Tgt::Window, &name[2..])
            }
            name if name.starts_with("__")
                || name
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '$') =>
            {
                // a page global: ask the page's own engine. A function it holds (an `exposeFunction` binding) is
                // handed back as a callable that forwards the call to it.
                let is_fn = matches!(
                    self.engine.evaluate_once(self.env.page, &format!("typeof window.{name}")),
                    Ok(crate::substrate::Value::Str(t)) if t == "function"
                );
                if is_fn {
                    return Ok(V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(name)))));
                }
                match self
                    .engine
                    .evaluate_once(self.env.page, &format!("window.{name}"))
                {
                    Ok(crate::substrate::Value::Str(s)) => V::str(&s),
                    Ok(crate::substrate::Value::Num(n)) => V::Num(n as f64),
                    Ok(crate::substrate::Value::Bool(b)) => V::Bool(b),
                    Ok(crate::substrate::Value::Null) | Err(_) => V::Undef,
                    Ok(_) => V::Undef,
                }
            }
            _ => V::Undef,
        })
    }

    pub(super) fn element_get(&mut self, i: usize, this: &V, key: &str) -> R {
        let tag = self.tag(i);
        let attr_bool = |me: &Self, n: &str| V::Bool(me.attr(i, n).is_some());
        let attr_str = |me: &Self, n: &str| V::str(&me.attr(i, n).unwrap_or_default());
        Ok(match key {
            "nodeType" => V::Num(1.0),
            "tagName" | "nodeName" => V::str(&tag.to_ascii_uppercase()),
            "localName" => V::str(&tag),
            "id" => attr_str(self, "id"),
            "className" => attr_str(self, "class"),
            "name" => attr_str(self, "name"),
            "title" => attr_str(self, "title"),
            "lang" => attr_str(self, "lang"),
            "placeholder" => attr_str(self, "placeholder"),
            "alt" => attr_str(self, "alt"),
            "htmlFor" => attr_str(self, "for"),
            "type" => {
                let t = self.input_type(i);
                V::str(&if tag == "input" && t.is_empty() {
                    "text".to_string()
                } else if tag == "select" {
                    "select-one".to_string()
                } else if tag == "textarea" {
                    "textarea".to_string()
                } else {
                    t
                })
            }
            "srcdoc" | "sandbox" | "allow" => attr_str(self, key),
            "href" | "src" => {
                let raw = self.attr(i, key).unwrap_or_default();
                V::str(&if raw.is_empty() {
                    raw
                } else {
                    crate::cdp::input::resolve_url(&self.env.url, &raw)
                })
            }
            "textContent" => V::str(&self.with_doc(|d| text_content(d, i)).unwrap_or_default()),
            "text" if matches!(tag.as_str(), "script" | "title" | "a") => {
                V::str(&self.with_doc(|d| text_content(d, i)).unwrap_or_default())
            }
            "innerText" | "outerText" => {
                let t = self
                    .with_doc(|d| {
                        let sheet = self.sheet_for(d);
                        let mut out = String::new();
                        push_rendered_text(d, &sheet, i, &mut out);
                        out
                    })
                    .unwrap_or_default();
                V::str(t.trim_matches(|c: char| c == '\n' || c == ' '))
            }
            "innerHTML" => V::str(&self.with_doc(|d| d.children_html(i)).unwrap_or_default()),
            "outerHTML" => V::str(&self.with_doc(|d| d.outer_html(i)).unwrap_or_default()),
            "value" => V::str(&self.element_value(i)),
            "checked" => attr_bool(self, "checked"),
            "disabled" => attr_bool(self, "disabled"),
            "readOnly" => attr_bool(self, "readonly"),
            "required" => attr_bool(self, "required"),
            "multiple" => attr_bool(self, "multiple"),
            "hidden" => attr_bool(self, "hidden"),
            "selected" => attr_bool(self, "selected"),
            "open" => attr_bool(self, "open"),
            "defaultChecked" => attr_bool(self, "checked"),
            // the `value` attribute (a textarea's default is its text)
            "defaultValue" if tag == "textarea" => {
                V::str(&self.with_doc(|d| text_content(d, i)).unwrap_or_default())
            }
            "defaultValue" => V::str(&self.attr(i, "value").unwrap_or_default()),
            "label" if tag == "option" => V::str(&self.attr(i, "label").unwrap_or_else(|| {
                self.with_doc(|d| text_content(d, i))
                    .unwrap_or_default()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })),
            "text" if tag == "option" => {
                V::str(&self.with_doc(|d| text_content(d, i)).unwrap_or_default())
            }
            "isConnected" => V::Bool(self.is_connected(i)),
            "namespaceURI" => V::str(
                &self
                    .with_doc(|d| d.elements.get(i).and_then(|e| e.namespace_uri.clone()))
                    .flatten()
                    .unwrap_or_else(|| "http://www.w3.org/1999/xhtml".to_string()),
            ),
            "isContentEditable" => V::Bool(matches!(
                self.attr(i, "contenteditable").as_deref(),
                Some("" | "true" | "plaintext-only")
            )),
            "tabIndex" => V::Num(
                self.attr(i, "tabindex")
                    .and_then(|t| t.trim().parse::<f64>().ok())
                    .unwrap_or(
                        if matches!(
                            tag.as_str(),
                            "a" | "button" | "input" | "select" | "textarea"
                        ) {
                            0.0
                        } else {
                            -1.0
                        },
                    ),
            ),
            "ownerDocument" => match self.get_expando(&super::world::Tgt::Element(i), "%owner") {
                Some(o) if !matches!(o, V::Undef) => o,
                _ => V::host(Host::Document),
            },
            "parentElement" => self.parent_of(i).map_or(V::Null, |p| self.elem(p)),
            "parentNode" => match self.parent_of(i) {
                Some(p) => self.elem(p),
                None if self
                    .with_doc(|d| d.document_element == Some(i))
                    .unwrap_or(false) =>
                {
                    V::host(Host::Document)
                }
                None => V::Null,
            },
            "elements" if tag == "form" => self.collection(
                self.with_doc(|d| super::super::input::form_controls(d, i))
                    .unwrap_or_default(),
            ),
            "length" if tag == "form" => V::Num(
                self.with_doc(|d| super::super::input::form_controls(d, i).len())
                    .unwrap_or(0) as f64,
            ),
            "method" if tag == "form" => {
                let m = self
                    .attr(i, "method")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                V::str(if matches!(m.as_str(), "post" | "dialog") {
                    &m
                } else {
                    "get"
                })
            }
            "action" if tag == "form" => V::str(&crate::cdp::input::resolve_url(
                &self.env.url,
                &self.attr(i, "action").unwrap_or_default(),
            )),
            "form"
                if matches!(
                    tag.as_str(),
                    "input" | "select" | "textarea" | "button" | "fieldset" | "output" | "object"
                ) =>
            {
                let owner = self
                    .with_doc(|d| super::super::input::owner_form(d, i))
                    .flatten();
                owner.map_or(V::Null, |f| self.elem(f))
            }
            "inert" => attr_bool(self, "inert"),
            "children" => V::array(self.child_elements(i)),
            "childNodes" => V::array(self.child_nodes(i)),
            "childElementCount" => V::Num(self.child_elements(i).len() as f64),
            "firstChild" => self.child_nodes(i).first().cloned().unwrap_or(V::Null),
            "lastChild" => self.child_nodes(i).last().cloned().unwrap_or(V::Null),
            "firstElementChild" => self.child_elements(i).first().cloned().unwrap_or(V::Null),
            "lastElementChild" => self.child_elements(i).last().cloned().unwrap_or(V::Null),
            "nextSibling" => self.sibling(i, 1, false),
            "previousSibling" => self.sibling(i, -1, false),
            "nextElementSibling" => self.sibling(i, 1, true),
            "previousElementSibling" => self.sibling(i, -1, true),
            "classList" => V::host(Host::ClassList(i)),
            "style" => V::host(Host::Style(i)),
            "content" if tag == "template" => self.template_content(i),
            "contentWindow" if tag == "iframe" || tag == "frame" => self.iframe_content(i, false),
            "contentDocument" if tag == "iframe" || tag == "frame" => self.iframe_content(i, true),
            "shadowRoot" => self.shadow_root_of(i).unwrap_or(V::Null),
            "adoptedStyleSheets" => self
                .get_expando(&super::world::Tgt::Element(i), key)
                .unwrap_or_else(|| V::array(vec![])),
            "assignedSlot" | "offsetParent" | "form" | "control" | "files" | "labels" => {
                if key == "control" {
                    return Ok(self.label_control(i).map_or(V::Null, |c| self.elem(c)));
                }
                if key == "labels" {
                    return Ok(V::array(
                        self.labels_of(i)
                            .into_iter()
                            .map(|l| self.elem(l))
                            .collect(),
                    ));
                }
                if key == "files" {
                    return Ok(self
                        .get_expando(&super::world::Tgt::Element(i), "%files")
                        .unwrap_or_else(|| V::array(vec![])));
                }
                V::Null
            }
            "options" if tag == "select" => V::array(
                self.with_doc(|d| {
                    crate::engine::select_options(d, i)
                        .into_iter()
                        .map(|o| V::host(Host::Element(o)))
                        .collect()
                })
                .unwrap_or_default(),
            ),
            "selectedOptions" if tag == "select" => {
                let opts = self
                    .with_doc(|d| crate::engine::select_options(d, i))
                    .unwrap_or_default();
                let v = self.element_value(i);
                V::array(
                    opts.into_iter()
                        .filter(|&o| {
                            self.attr(o, "selected").is_some() || self.element_value(o) == v
                        })
                        .take(1)
                        .map(|o| V::host(Host::Element(o)))
                        .collect(),
                )
            }
            "selectedIndex" if tag == "select" => {
                let v = self.element_value(i);
                let opts = self
                    .with_doc(|d| crate::engine::select_options(d, i))
                    .unwrap_or_default();
                let pos = opts.iter().position(|&o| self.element_value(o) == v);
                V::Num(pos.map_or(-1.0, |p| p as f64))
            }
            "index" if tag == "option" => {
                let sel = self.with_doc(|d| {
                    let mut cur = d.elements.get(i).and_then(|e| e.node.parent);
                    while let Some(p) = cur {
                        if d.elements
                            .get(p)
                            .is_some_and(|e| e.tag_name.eq_ignore_ascii_case("select"))
                        {
                            return crate::engine::select_options(d, p)
                                .iter()
                                .position(|&o| o == i);
                        }
                        cur = d.elements.get(p).and_then(|e| e.node.parent);
                    }
                    None
                });
                V::Num(sel.flatten().map_or(0.0, |p| p as f64))
            }
            "selectionStart" | "selectionEnd" => {
                V::Num(self.element_value(i).chars().count() as f64)
            }
            "attributes" => {
                let items = self
                    .with_doc(|d| {
                        d.elements.get(i).map(|e| {
                            e.attributes
                                .iter()
                                .map(|(k, v)| {
                                    V::object(vec![("name", V::str(&k)), ("value", V::str(&v))])
                                })
                                .collect::<Vec<_>>()
                        })
                    })
                    .flatten()
                    .unwrap_or_default();
                V::array(items)
            }
            "dataset" => V::host(Host::Dataset(i)),
            "offsetWidth" | "clientWidth" | "scrollWidth" | "offsetHeight" | "clientHeight"
            | "scrollHeight" => {
                let r = self.rect_of(i);
                let mut v = r.map_or(0, |r| if key.ends_with("Width") { r.w } else { r.h });
                if key.starts_with("scroll") {
                    // the extent of the content, which exceeds the box when it overflows
                    if let Some(me) = r {
                        let kids = self.with_doc(|d| {
                            let mut out = Vec::new();
                            d.walk_children(i, &mut |idx, _| out.push(idx));
                            out
                        });
                        for k in kids.unwrap_or_default() {
                            if let Some(c) = self.rect_of(k) {
                                let extent = if key.ends_with("Width") {
                                    c.x + c.w - me.x
                                } else {
                                    c.y + c.h - me.y
                                };
                                v = v.max(extent);
                            }
                        }
                    }
                }
                V::Num(v as f64)
            }
            "offsetLeft" | "offsetTop" => {
                V::Num(
                    self.rect_of(i)
                        .map_or(0, |r| if key == "offsetLeft" { r.x } else { r.y })
                        as f64,
                )
            }
            "scrollTop" | "scrollLeft" | "clientTop" | "clientLeft" => V::Num(0.0),
            k if k.starts_with("on") && k.len() > 2 && ELEMENT_METHODS.iter().all(|m| *m != k) => {
                self.handler_property(&super::world::Tgt::Element(i), &k[2..])
            }
            _ => match self.get_expando(&super::world::Tgt::Element(i), key) {
                Some(v) => v,
                None => match self.named_form_control(i, &tag, key) {
                    Some(c) => c,
                    None => match self.ce_member(i, this, key)? {
                        Some(v) => v,
                        None => method_or_undefined(this, key, ELEMENT_METHODS),
                    },
                },
            },
        })
    }

    /// `<label>` elements that label `idx` (wrapping labels and `for=` references).
    pub(super) fn labels_of(&self, idx: usize) -> Vec<usize> {
        self.with_doc(|d| {
            let id = d
                .elements
                .get(idx)
                .and_then(|e| e.attr("id"))
                .unwrap_or("")
                .to_string();
            let mut out = Vec::new();
            for (li, l) in d.elements.iter().enumerate() {
                if !l.tag_name.eq_ignore_ascii_case("label") {
                    continue;
                }
                let for_attr = l.attr("for");
                let wraps = {
                    let mut cur = d.elements.get(idx).and_then(|e| e.node.parent);
                    let mut found = false;
                    while let Some(p) = cur {
                        if p == li {
                            found = true;
                            break;
                        }
                        cur = d.elements.get(p).and_then(|e| e.node.parent);
                    }
                    found
                };
                let tag = d
                    .elements
                    .get(idx)
                    .map(|e| e.tag_name.to_ascii_lowercase())
                    .unwrap_or_default();
                let labelable = matches!(
                    tag.as_str(),
                    "input" | "textarea" | "select" | "button" | "meter" | "output" | "progress"
                );
                if labelable
                    && ((for_attr.is_some() && for_attr == Some(id.as_str()) && !id.is_empty())
                        || (for_attr.is_none() && wraps))
                {
                    out.push(li);
                }
            }
            out
        })
        .unwrap_or_default()
    }

    /// The control a `<label>` activates.
    pub(super) fn label_control(&self, label: usize) -> Option<usize> {
        self.with_doc(|d| {
            let l = d.elements.get(label)?;
            if !l.tag_name.eq_ignore_ascii_case("label") {
                return None;
            }
            if let Some(f) = l.attr("for") {
                return d.get_element_by_id(f);
            }
            let mut found = None;
            d.walk_children(label, &mut |i, e| {
                if found.is_none()
                    && matches!(
                        e.tag_name.to_ascii_lowercase().as_str(),
                        "input" | "textarea" | "select" | "button"
                    )
                {
                    found = Some(i);
                }
            });
            found
        })
        .flatten()
    }

    // ───────────────────────────── property writes ─────────────────────────────

    pub(super) fn host_set(&mut self, h: &Host, key: &str, v: V) -> R<()> {
        if let Host::Remote(p, inner) = h {
            return self.remote_set(*p, inner, key, v);
        }
        if key == "adoptedStyleSheets" {
            match h {
                Host::Document => return self.set_adopted_sheets(&super::world::Tgt::Document, v),
                Host::Element(i) => {
                    return self.set_adopted_sheets(&super::world::Tgt::Element(*i), v)
                }
                _ => {}
            }
        }
        match h {
            Host::Element(i) => self.element_set(*i, key, v),
            Host::Window => {
                if key.starts_with("on") && key.len() > 2 && !matches!(v, V::Str(_)) {
                    self.set_handler_property(super::world::Tgt::Window, &key[2..], v);
                    return Ok(());
                }
                self.global.declare(key, v.clone());
                // primitives are also visible to the page's own evaluator (Playwright's init scripts read them there)
                let lit = match &v {
                    V::Str(s) => serde_json::to_string(&**s).ok(),
                    V::Num(n) => Some(num_to_string(*n)),
                    V::Bool(b) => Some(b.to_string()),
                    V::Null => Some("null".into()),
                    _ => None,
                };
                if let Some(lit) = lit {
                    let _ = self
                        .engine
                        .evaluate_once(self.env.page, &format!("window.{key} = {lit}"));
                }
                Ok(())
            }
            Host::Style(i) => self.style_set(*i, key, v),
            Host::TextNode(t) if matches!(key, "data" | "nodeValue" | "textContent") => {
                let s = if v.is_nullish() {
                    String::new()
                } else {
                    self.to_str(&v)?
                };
                self.set_text_data(*t, s);
                Ok(())
            }
            Host::TextNode(t) => {
                self.set_expando(super::world::Tgt::Element(usize::MAX - *t), key, v);
                Ok(())
            }
            Host::Storage(local) => self.storage_put(*local, key, v),
            Host::Dataset(i) => {
                let s = self.to_str(&v)?;
                self.set_attr(*i, &dataset_attr(key), Some(s));
                Ok(())
            }
            // `X.prototype[key] = v` is an ordinary write on the prototype object (see `set_member`)
            Host::Proto(_) => Ok(()),
            Host::Location => self.location_set(key, v),
            Host::Document if key.starts_with("on") && key.len() > 2 => {
                self.set_handler_property(super::world::Tgt::Document, &key[2..], v);
                Ok(())
            }
            Host::Document if key == "cookie" => {
                let s = self.to_str(&v)?;
                let lit = serde_json::to_string(&s).unwrap_or_default();
                let _ = self
                    .engine
                    .evaluate_once(self.env.page, &format!("document.cookie = {lit}"));
                Ok(())
            }
            Host::Document if key == "title" => {
                let t = self.to_str(&v)?;
                self.mutate(|d| {
                    match d.get_elements_by_tag_name("title").first() {
                        Some(&i) => d.set_text_content(i, &t),
                        None => {}
                    }
                    d.title = t;
                });
                Ok(())
            }
            other => Err(Ctl::Unsupported(format!("setting `{key}` on {other:?}"))),
        }
    }

    pub(super) fn set_attr(&mut self, i: usize, name: &str, value: Option<String>) {
        let ce_old = if self
            .get_expando(&super::world::Tgt::Element(i), "%ce_class")
            .is_some()
        {
            Some(
                self.with_doc(|d| {
                    d.elements.get(i).and_then(|e| {
                        e.attributes
                            .iter()
                            .find(|(k, _)| k.as_ref() as &str == name)
                            .map(|(_, v)| v.to_string())
                    })
                })
                .flatten(),
            )
        } else {
            None
        };
        self.dom_note(super::world::DomEv::Attr(i, name.to_string()));
        if !self.w().observers.is_empty() {
            let old = self
                .with_doc(|d| {
                    d.elements.get(i).and_then(|e| {
                        e.attributes
                            .iter()
                            .find(|(k, _)| k.as_ref() as &str == name)
                            .map(|(_, v)| v.to_string())
                    })
                })
                .flatten();
            if old != value {
                self.w()
                    .mut_log
                    .push(super::world::Logged::Attr(i, name.to_string(), old));
            }
        }
        self.mutate(|d| d.set_attribute(i, name, value.as_deref()));
        if let Some(old) = ce_old {
            if old != value {
                self.ce_attribute_changed(i, name, old.as_deref(), value.as_deref());
            }
        }
    }

    pub(super) fn element_set(&mut self, i: usize, key: &str, v: V) -> R<()> {
        let tag = self.tag(i);
        match key {
            "value" => {
                let s = if v.is_nullish() {
                    String::new()
                } else {
                    self.to_str(&v)?
                };
                if tag == "select" {
                    let opts = self
                        .with_doc(|d| crate::engine::select_options(d, i))
                        .unwrap_or_default();
                    let target = if matches!(v, V::Undef) {
                        None
                    } else {
                        opts.iter().copied().find(|&o| self.element_value(o) == s)
                    };
                    for o in opts {
                        self.set_attr(
                            o,
                            "selected",
                            if Some(o) == target {
                                Some(String::new())
                            } else {
                                None
                            },
                        );
                    }
                } else {
                    self.set_attr(i, "value", Some(s));
                }
                Ok(())
            }
            "defaultValue" if tag == "input" => {
                let s = if v.is_nullish() {
                    String::new()
                } else {
                    self.to_str(&v)?
                };
                self.set_attr(i, "value", Some(s));
                Ok(())
            }
            "files" if tag == "input" => {
                // `input.files = dataTransfer.files` (or another input's list)
                let list = V::array(self.iterate(&v)?);
                self.set_expando(super::world::Tgt::Element(i), "%files", list);
                Ok(())
            }
            "selectedIndex" if tag == "select" => {
                let n = self.to_num(&v)?;
                let opts = self
                    .with_doc(|d| crate::engine::select_options(d, i))
                    .unwrap_or_default();
                for (k, o) in opts.into_iter().enumerate() {
                    self.set_attr(
                        o,
                        "selected",
                        if n >= 0.0 && k == n as usize {
                            Some(String::new())
                        } else {
                            None
                        },
                    );
                }
                Ok(())
            }
            "selected" if tag == "option" && v.truthy() => {
                // choosing an option of a single-select unchooses the others
                let siblings = self
                    .with_doc(|d| {
                        let mut cur = d.elements.get(i).and_then(|e| e.node.parent);
                        while let Some(p) = cur {
                            if d.elements
                                .get(p)
                                .is_some_and(|e| e.tag_name.eq_ignore_ascii_case("select"))
                            {
                                let multiple = d.elements[p].attr("multiple").is_some();
                                return if multiple {
                                    Vec::new()
                                } else {
                                    crate::engine::select_options(d, p)
                                };
                            }
                            cur = d.elements.get(p).and_then(|e| e.node.parent);
                        }
                        Vec::new()
                    })
                    .unwrap_or_default();
                for o in siblings.into_iter().filter(|&o| o != i) {
                    self.set_attr(o, "selected", None);
                }
                self.set_attr(i, "selected", Some(String::new()));
                Ok(())
            }
            "checked" | "disabled" | "selected" | "hidden" | "required" | "multiple" | "open" => {
                let on = v.truthy();
                self.set_attr(i, key, if on { Some(String::new()) } else { None });
                Ok(())
            }
            "readOnly" => {
                self.set_attr(
                    i,
                    "readonly",
                    if v.truthy() {
                        Some(String::new())
                    } else {
                        None
                    },
                );
                Ok(())
            }
            "textContent" | "innerText" => {
                let s = self.to_str(&v)?;
                self.mutate(|d| d.set_text_content(i, &s));
                Ok(())
            }
            // `HTMLScriptElement.text`, `HTMLTitleElement.text`, `HTMLAnchorElement.text`: the element's text
            "text" if matches!(tag.as_str(), "script" | "title" | "a") => {
                let s = self.to_str(&v)?;
                self.mutate(|d| d.set_text_content(i, &s));
                Ok(())
            }
            "id" | "className" | "title" | "name" | "placeholder" | "lang" | "type" => {
                let s = self.to_str(&v)?;
                let attr = if key == "className" { "class" } else { key };
                self.set_attr(i, attr, Some(s));
                Ok(())
            }
            "innerHTML" => {
                let s = if v.is_nullish() {
                    String::new()
                } else {
                    self.to_str(&v)?
                };
                self.set_inner_html_v(i, &s);
                Ok(())
            }
            "outerHTML" => {
                let s = self.to_str(&v)?;
                self.set_outer_html_v(i, &s);
                Ok(())
            }
            "href" | "src" | "action" | "method" | "target" | "rel" | "for" | "htmlFor" | "min"
            | "max" | "step" | "pattern" | "autocomplete" | "role" | "accept" | "enctype"
            | "wrap" | "dir" | "slot" | "alt" | "srcset" | "media" | "content" | "charset"
            | "colspan" | "rowspan" | "accesskey" | "srcdoc" | "sandbox" | "allow" => {
                let s = self.to_str(&v)?;
                let attr = if key == "htmlFor" { "for" } else { key };
                self.set_attr(i, attr, Some(s));
                if key == "src" && tag == "img" {
                    self.start_image_load(i)?;
                }
                Ok(())
            }
            "tabIndex" => {
                let n = self.to_num(&v)?;
                self.set_attr(i, "tabindex", Some(num_to_string(n)));
                Ok(())
            }
            "scrollTop" | "scrollLeft" => Ok(()),
            k if k.starts_with("on") && k.len() > 2 => {
                self.set_handler_property(super::world::Tgt::Element(i), &k[2..], v);
                Ok(())
            }
            other => {
                // an expando: kept on the page's side so a later read through another handle finds it
                self.set_expando(super::world::Tgt::Element(i), other, v);
                Ok(())
            }
        }
    }
}

pub(super) fn rect_v(x: i64, y: i64, w: i64, h: i64) -> V {
    V::object(vec![
        ("x", V::Num(x as f64)),
        ("y", V::Num(y as f64)),
        ("width", V::Num(w as f64)),
        ("height", V::Num(h as f64)),
        ("top", V::Num(y as f64)),
        ("left", V::Num(x as f64)),
        ("right", V::Num((x + w) as f64)),
        ("bottom", V::Num((y + h) as f64)),
    ])
}

/// `dataset.fooBar` → `data-foo-bar`.
pub(super) fn dataset_attr(key: &str) -> String {
    let mut out = String::from("data-");
    for c in key.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// `data-foo-bar` → `fooBar`.
pub(super) fn dataset_key(attr: &str) -> Option<String> {
    let rest = attr.strip_prefix("data-")?;
    let mut out = String::new();
    let mut up = false;
    for c in rest.chars() {
        if c == '-' {
            up = true;
        } else if up {
            out.push(c.to_ascii_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    Some(out)
}
