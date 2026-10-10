//! Host objects: `document`, `window`, elements, text nodes, styles and the small globals the
//! injected scripts touch. Everything reads and writes the engine's real document.

use super::eval::*;
use super::value::*;
use crate::cdp::dom::selector;
use crate::dom::{ChildRef, Document};
use crate::layout::ElementRect;
use std::rc::Rc;

pub(super) fn arg(args: &[V], i: usize) -> V {
    args.get(i).cloned().unwrap_or(V::Undef)
}

const BLOCK_TAGS: &[&str] = &[
    "address", "article", "aside", "blockquote", "br", "dd", "details", "div", "dl", "dt",
    "fieldset", "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6",
    "header", "hr", "li", "main", "nav", "ol", "p", "pre", "section", "table", "tr", "ul",
];

fn camel_to_kebab(s: &str) -> String {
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
                ChildRef::Text(t) => {
                    if let Some(n) = doc.nodes.get(*t) {
                        out.push_str(&n.node_value);
                    }
                }
                ChildRef::Element(e) => out.push_str(&text_content(doc, *e)),
            }
        }
    }
    out
}

fn inner_html(doc: &Document, idx: usize) -> String {
    let mut out = String::new();
    if let Some(el) = doc.elements.get(idx) {
        for c in &el.node.children {
            match c {
                ChildRef::Text(t) => {
                    if let Some(n) = doc.nodes.get(*t) {
                        out.push_str(&n.node_value);
                    }
                }
                ChildRef::Element(e) => out.push_str(&doc.outer_html(*e)),
            }
        }
    }
    out
}

fn push_rendered_text(doc: &Document, sheet: &crate::css::Stylesheet, idx: usize, out: &mut String) {
    let Some(el) = doc.elements.get(idx) else { return };
    let tag = el.tag_name.to_ascii_lowercase();
    if matches!(tag.as_str(), "script" | "style" | "template" | "head" | "title" | "noscript")
        || !crate::cdp::dom::generates_box(doc, idx)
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
                    let mut prev_space = out.ends_with(' ') || out.ends_with('\n') || out.is_empty();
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
        self.with_doc(|doc| crate::css::computed_style(doc, &self.sheet_for(doc), idx))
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

    fn tag(&self, idx: usize) -> String {
        self.with_doc(|d| d.elements.get(idx).map(|e| e.tag_name.to_ascii_lowercase()))
            .flatten()
            .unwrap_or_default()
    }

    pub(super) fn attr(&self, idx: usize, name: &str) -> Option<String> {
        self.with_doc(|d| d.elements.get(idx).and_then(|e| e.attr(name).map(ToString::to_string)))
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
                    let ty = d.elements.get(idx).and_then(|e| e.attr("type")).unwrap_or("");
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
        self.attr(idx, "type").unwrap_or_default().to_ascii_lowercase()
    }

    fn elem(&self, i: usize) -> V {
        V::host(Host::Element(i))
    }

    fn node_ref(c: &ChildRef) -> V {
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

    fn child_elements(&self, idx: usize) -> Vec<V> {
        self.with_doc(|d| crate::cdp::dom::element_children(d, idx).into_iter().map(|i| V::host(Host::Element(i))).collect())
            .unwrap_or_default()
    }

    fn parent_of(&self, idx: usize) -> Option<usize> {
        self.with_doc(|d| d.elements.get(idx).and_then(|e| e.node.parent)).flatten()
    }

    fn sibling(&self, idx: usize, delta: i64, elements_only: bool) -> V {
        let Some(p) = self.parent_of(idx) else { return V::Null };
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
            Err(e) => throw(self, "SyntaxError", &format!("'{css}' is not a valid selector: {}", e.0)),
        }
    }

    fn matches_css(&mut self, idx: usize, css: &str) -> R<bool> {
        let focused = self.engine.focused_element(self.env.page);
        let parsed = selector::parse(css);
        match parsed {
            Ok(list) => Ok(self
                .with_doc(|doc| list.matches(selector::Ctx { doc, focused }, idx))
                .unwrap_or(false)),
            Err(e) => throw(self, "SyntaxError", &format!("'{css}' is not a valid selector: {}", e.0)),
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

    fn rect_object(&mut self, idx: usize) -> V {
        let (sx, sy) = self.env.scroll;
        let r = self.rect_of(idx).filter(|_| self.with_doc(|d| crate::cdp::dom::generates_box(d, idx)).unwrap_or(false));
        let (x, y, w, h) = r.map_or((0, 0, 0, 0), |r| (r.x - sx, r.y - sy, r.w, r.h));
        rect_v(x, y, w, h)
    }

    pub(super) fn host_to_string(&mut self, h: &Host) -> String {
        match h {
            Host::Element(i) => {
                let tag = self.tag(*i);
                format!("[object HTML{}Element]", tag.get(..1).unwrap_or("").to_ascii_uppercase() + tag.get(1..).unwrap_or(""))
            }
            Host::Document => "[object HTMLDocument]".into(),
            Host::Window => "[object Window]".into(),
            Host::TextNode(_) => "[object Text]".into(),
            Host::Location => self.env.url.clone(),
            Host::Global(g) => format!("function {g}() {{ [native code] }}"),
            _ => "[object Object]".into(),
        }
    }

    pub(super) fn host_iterate(&mut self, h: &Host) -> R<Vec<V>> {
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
        match h {
            Host::Element(i) => self.element_get(*i, this, key),
            Host::TextNode(t) => self.text_get(*t, this, key),
            Host::Document => self.document_get(this, key),
            Host::Window => self.window_get(this, key),
            Host::Style(i) => {
                let cs = self.computed(*i);
                if key == "getPropertyValue" || key == "length" {
                    return Ok(if key == "length" {
                        V::Num(cs.iter().count() as f64)
                    } else {
                        V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key))))
                    });
                }
                Ok(cs.get(&camel_to_kebab(key)).map_or_else(
                    || if key.chars().next().is_some_and(char::is_lowercase) { V::str("") } else { V::Undef },
                    V::str,
                ))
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
                let hostname = authority.rsplit('@').next().unwrap_or("").split(':').next().unwrap_or("");
                Ok(match key {
                    "href" => V::str(&u),
                    "origin" => V::str(&format!("{scheme}://{authority}")),
                    "protocol" => V::str(&format!("{scheme}:")),
                    "host" => V::str(authority),
                    "hostname" => V::str(hostname),
                    "pathname" => V::str(if path.is_empty() { "/" } else { path }),
                    "search" => V::str(&search),
                    "hash" => V::str(&hash),
                    _ => V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key)))),
                })
            }
            Host::Selection => Ok(match key {
                "rangeCount" => V::Num(0.0),
                "type" => V::str("None"),
                "isCollapsed" => V::Bool(true),
                _ => V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key)))),
            }),
            Host::Global(g) => Ok(match (*g, key) {
                ("Math", "PI") => V::Num(std::f64::consts::PI),
                ("Math", "E") => V::Num(std::f64::consts::E),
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
                _ => V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key)))),
            }),
            Host::Console | Host::Injected | Host::InjectedUtils | Host::PuppeteerUtil | Host::HitInterceptor => {
                self.special_get(h, this, key)
            }
        }
    }

    fn text_get(&mut self, t: usize, this: &V, key: &str) -> R {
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
            "nextSibling" | "previousSibling" | "firstChild" | "lastChild" | "childNodes" => {
                if key == "childNodes" { V::array(vec![]) } else { V::Null }
            }
            _ => V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key)))),
        })
    }

    fn document_get(&mut self, this: &V, key: &str) -> R {
        let root = self.with_doc(|d| d.document_element).flatten();
        let first_tag = |me: &Self, tag: &str| -> V {
            me.with_doc(|d| d.get_elements_by_tag_name(tag).first().copied())
                .flatten()
                .map_or(V::Null, |i| V::host(Host::Element(i)))
        };
        Ok(match key {
            "nodeType" => V::Num(9.0),
            "nodeName" => V::str("#document"),
            "documentElement" => root.map_or(V::Null, |i| self.elem(i)),
            "body" => first_tag(self, "body"),
            "head" => first_tag(self, "head"),
            "title" => {
                let t = self.with_doc(|d| {
                    d.get_elements_by_tag_name("title").first().map(|&i| text_content(d, i)).unwrap_or_else(|| d.title.clone())
                });
                V::str(t.unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ").as_str())
            }
            "readyState" => V::str("complete"),
            "URL" | "documentURI" | "baseURI" => V::str(&self.env.url),
            "location" => V::host(Host::Location),
            "defaultView" => V::host(Host::Window),
            "ownerDocument" => V::Null,
            "characterSet" | "charset" => V::str("UTF-8"),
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
            _ => V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key)))),
        })
    }

    fn doctype_node(&self) -> V {
        if self.with_doc(|d| d.has_doctype).unwrap_or(false) {
            V::object(vec![("nodeType", V::Num(10.0)), ("name", V::str("html")), ("nodeName", V::str("html"))])
        } else {
            V::Null
        }
    }

    fn window_get(&mut self, this: &V, key: &str) -> R {
        let (vw, vh) = self.env.viewport;
        Ok(match key {
            "innerWidth" | "outerWidth" => V::Num(vw as f64),
            "innerHeight" | "outerHeight" => V::Num(vh as f64),
            "devicePixelRatio" => V::Num(self.env.device_scale_factor),
            "scrollX" | "pageXOffset" => V::Num(self.env.scroll.0 as f64),
            "scrollY" | "pageYOffset" => V::Num(self.env.scroll.1 as f64),
            "document" => V::host(Host::Document),
            "location" => V::host(Host::Location),
            "window" | "self" | "globalThis" | "top" | "parent" => V::host(Host::Window),
            "isSecureContext" => V::Bool(self.env.url.starts_with("https://")),
            "userAgent" => V::str(&self.env.user_agent),
            "length" => V::Num(0.0),
            "name" => V::str(""),
            "origin" => V::str(self.env.url.split('/').take(3).collect::<Vec<_>>().join("/").as_str()),
            "matchMedia" | "getComputedStyle" | "getSelection" | "eval" | "now" | "setTimeout" | "clearTimeout"
            | "requestAnimationFrame" | "cancelAnimationFrame" | "addEventListener" | "removeEventListener"
            | "dispatchEvent" | "scrollTo" | "scrollBy" | "scroll" | "focus" | "blur" => {
                V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key))))
            }
            "performance" | "navigator" | "history" | "screen" => this.clone(),
            "innerHTML" => V::Undef,
            name if name.starts_with("__") || name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') => {
                // a page global: ask the page's own engine
                match self.engine.evaluate(self.env.page, &format!("window.{name}")) {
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

    fn element_get(&mut self, i: usize, this: &V, key: &str) -> R {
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
                V::str(&if tag == "input" && t.is_empty() { "text".to_string() } else if tag == "select" { "select-one".to_string() } else if tag == "textarea" { "textarea".to_string() } else { t })
            }
            "href" | "src" => {
                let raw = self.attr(i, key).unwrap_or_default();
                V::str(&if raw.is_empty() { raw } else { crate::cdp::input::resolve_url(&self.env.url, &raw) })
            }
            "textContent" => V::str(&self.with_doc(|d| text_content(d, i)).unwrap_or_default()),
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
            "innerHTML" => V::str(&self.with_doc(|d| inner_html(d, i)).unwrap_or_default()),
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
            "label" if tag == "option" => V::str(
                &self.attr(i, "label").unwrap_or_else(|| self.with_doc(|d| text_content(d, i)).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ")),
            ),
            "text" if tag == "option" => V::str(&self.with_doc(|d| text_content(d, i)).unwrap_or_default()),
            "isConnected" => V::Bool(self.is_connected(i)),
            "namespaceURI" => V::str(
                &self
                    .with_doc(|d| d.elements.get(i).and_then(|e| e.namespace_uri.clone()))
                    .flatten()
                    .unwrap_or_else(|| "http://www.w3.org/1999/xhtml".to_string()),
            ),
            "isContentEditable" => V::Bool(matches!(self.attr(i, "contenteditable").as_deref(), Some("" | "true" | "plaintext-only"))),
            "tabIndex" => V::Num(self.attr(i, "tabindex").and_then(|t| t.trim().parse::<f64>().ok()).unwrap_or(if matches!(tag.as_str(), "a" | "button" | "input" | "select" | "textarea") { 0.0 } else { -1.0 })),
            "ownerDocument" => V::host(Host::Document),
            "parentElement" => self.parent_of(i).map_or(V::Null, |p| self.elem(p)),
            "parentNode" => self.parent_of(i).map_or_else(|| V::host(Host::Document), |p| self.elem(p)),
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
            "shadowRoot" | "assignedSlot" | "offsetParent" | "form" | "control" | "files" | "labels" => {
                if key == "control" {
                    return Ok(self.label_control(i).map_or(V::Null, |c| self.elem(c)));
                }
                if key == "labels" {
                    return Ok(V::array(self.labels_of(i).into_iter().map(|l| self.elem(l)).collect()));
                }
                if key == "files" {
                    return Ok(V::array(vec![]));
                }
                V::Null
            }
            "options" if tag == "select" => V::array(
                self.with_doc(|d| crate::engine::select_options(d, i).into_iter().map(|o| V::host(Host::Element(o))).collect())
                    .unwrap_or_default(),
            ),
            "selectedIndex" if tag == "select" => {
                let v = self.element_value(i);
                let opts = self.with_doc(|d| crate::engine::select_options(d, i)).unwrap_or_default();
                let pos = opts.iter().position(|&o| self.element_value(o) == v);
                V::Num(pos.map_or(-1.0, |p| p as f64))
            }
            "index" if tag == "option" => {
                let sel = self.with_doc(|d| {
                    let mut cur = d.elements.get(i).and_then(|e| e.node.parent);
                    while let Some(p) = cur {
                        if d.elements.get(p).is_some_and(|e| e.tag_name.eq_ignore_ascii_case("select")) {
                            return crate::engine::select_options(d, p).iter().position(|&o| o == i);
                        }
                        cur = d.elements.get(p).and_then(|e| e.node.parent);
                    }
                    None
                });
                V::Num(sel.flatten().map_or(0.0, |p| p as f64))
            }
            "selectionStart" | "selectionEnd" => V::Num(self.element_value(i).chars().count() as f64),
            "attributes" => {
                let items = self
                    .with_doc(|d| {
                        d.elements
                            .get(i)
                            .map(|e| e.attributes.iter().map(|(k, v)| V::object(vec![("name", V::str(&k)), ("value", V::str(&v))])).collect::<Vec<_>>())
                    })
                    .flatten()
                    .unwrap_or_default();
                V::array(items)
            }
            "dataset" => {
                let o = V::object(vec![]);
                let attrs: Vec<(String, String)> = self
                    .with_doc(|d| d.elements.get(i).map(|e| e.attributes.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()))
                    .flatten()
                    .unwrap_or_default();
                for (k, v) in attrs {
                    if let Some(rest) = k.strip_prefix("data-") {
                        let mut camel = String::new();
                        let mut up = false;
                        for c in rest.chars() {
                            if c == '-' {
                                up = true;
                            } else if up {
                                camel.push(c.to_ascii_uppercase());
                                up = false;
                            } else {
                                camel.push(c);
                            }
                        }
                        o.set_own(&camel, V::str(&v));
                    }
                }
                o
            }
            "offsetWidth" | "clientWidth" | "scrollWidth" | "offsetHeight" | "clientHeight" | "scrollHeight" => {
                let r = self.rect_of(i);
                let v = r.map_or(0, |r| if key.ends_with("Width") { r.w } else { r.h });
                V::Num(v as f64)
            }
            "offsetLeft" | "offsetTop" => V::Num(self.rect_of(i).map_or(0, |r| if key == "offsetLeft" { r.x } else { r.y }) as f64),
            "scrollTop" | "scrollLeft" | "clientTop" | "clientLeft" => V::Num(0.0),
            _ => V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key)))),
        })
    }

    /// `<label>` elements that label `idx` (wrapping labels and `for=` references).
    pub(super) fn labels_of(&self, idx: usize) -> Vec<usize> {
        self.with_doc(|d| {
            let id = d.elements.get(idx).and_then(|e| e.attr("id")).unwrap_or("").to_string();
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
                let tag = d.elements.get(idx).map(|e| e.tag_name.to_ascii_lowercase()).unwrap_or_default();
                let labelable = matches!(tag.as_str(), "input" | "textarea" | "select" | "button" | "meter" | "output" | "progress");
                if labelable && ((for_attr.is_some() && for_attr == Some(id.as_str()) && !id.is_empty()) || (for_attr.is_none() && wraps)) {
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
                if found.is_none() && matches!(e.tag_name.to_ascii_lowercase().as_str(), "input" | "textarea" | "select" | "button") {
                    found = Some(i);
                }
            });
            found
        })
        .flatten()
    }

    // ───────────────────────────── property writes ─────────────────────────────

    pub(super) fn host_set(&mut self, h: &Host, key: &str, v: V) -> R<()> {
        match h {
            Host::Element(i) => self.element_set(*i, key, v),
            Host::Window => {
                let lit = match &v {
                    V::Str(s) => serde_json::to_string(&**s).unwrap_or_default(),
                    V::Num(n) => num_to_string(*n),
                    V::Bool(b) => b.to_string(),
                    V::Null => "null".into(),
                    _ => return Err(Ctl::Unsupported(format!("assigning a non-primitive to window.{key}"))),
                };
                self.engine
                    .evaluate(self.env.page, &format!("window.{key} = {lit}"))
                    .map(|_| ())
                    .map_err(|e| Ctl::Throw(self.make_error("Error", &e)))
            }
            Host::Document if key == "title" => {
                let t = self.to_str(&v)?;
                self.mutate(|d| d.title = t);
                Ok(())
            }
            other => Err(Ctl::Unsupported(format!("setting `{key}` on {other:?}"))),
        }
    }

    fn set_attr(&mut self, i: usize, name: &str, value: Option<String>) {
        self.mutate(|d| {
            if let Some(e) = d.elements.get_mut(i) {
                match value {
                    Some(v) => e.set_attr(name, &v),
                    None => {
                        e.attributes.remove(&name.to_string());
                    }
                }
            }
        });
    }

    fn element_set(&mut self, i: usize, key: &str, v: V) -> R<()> {
        let tag = self.tag(i);
        match key {
            "value" => {
                let s = if v.is_nullish() { String::new() } else { self.to_str(&v)? };
                if tag == "select" {
                    let opts = self.with_doc(|d| crate::engine::select_options(d, i)).unwrap_or_default();
                    let target = if matches!(v, V::Undef) { None } else { opts.iter().copied().find(|&o| self.element_value(o) == s) };
                    for o in opts {
                        self.set_attr(o, "selected", if Some(o) == target { Some(String::new()) } else { None });
                    }
                } else {
                    self.set_attr(i, "value", Some(s));
                }
                Ok(())
            }
            "checked" | "disabled" | "selected" | "hidden" | "required" | "multiple" | "open" => {
                let on = v.truthy();
                self.set_attr(i, key, if on { Some(String::new()) } else { None });
                Ok(())
            }
            "readOnly" => {
                self.set_attr(i, "readonly", if v.truthy() { Some(String::new()) } else { None });
                Ok(())
            }
            "textContent" | "innerText" => {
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
            "scrollTop" | "scrollLeft" => Ok(()),
            other => Err(Ctl::Unsupported(format!("setting element.{other}"))),
        }
    }

    // ───────────────────────────── methods ─────────────────────────────

    pub(super) fn host_method(&mut self, h: &Host, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        match h {
            Host::Element(i) => self.element_method(*i, this, name, args),
            Host::Document => self.document_method(name, args),
            Host::Window => self.window_method(name, args),
            Host::Global(g) => {
                if let Some(v) = self.global_method(g, name, args)? {
                    return Ok(Some(v));
                }
                if *g == "XMLSerializer" && name == "serializeToString" {
                    let node = arg(args, 0);
                    return Ok(Some(match node.host_kind() {
                        Some(Host::Element(i)) => V::str(&self.with_doc(|d| d.outer_html(i)).unwrap_or_default()),
                        Some(Host::Document) => V::str(&self.with_doc(Document::serialize_html).unwrap_or_default()),
                        _ if matches!(node.own("nodeType"), Some(V::Num(n)) if n == 10.0) => V::str("<!DOCTYPE html>"),
                        _ => return Err(Ctl::Unsupported("XMLSerializer on this node type".into())),
                    }));
                }
                Ok(None)
            }
            Host::ClassList(i) => self.classlist_method(*i, name, args),
            Host::Style(i) if name == "getPropertyValue" => {
                let n = self.to_str(&arg(args, 0))?;
                Ok(Some(V::str(self.computed(*i).get(&n).unwrap_or(""))))
            }
            Host::Console => {
                let mut parts = Vec::new();
                for a in args {
                    parts.push(serde_json::to_string(&self.to_str(a)?).unwrap_or_default());
                }
                let level = match name {
                    "warn" | "error" | "info" | "debug" => name,
                    _ => "log",
                };
                let _ = self.engine.evaluate(self.env.page, &format!("console.{level}({})", parts.join(",")));
                Ok(Some(V::Undef))
            }
            Host::Selection => Ok(match name {
                "removeAllRanges" | "addRange" | "empty" | "removeRange" => Some(V::Undef),
                "toString" => Some(V::str("")),
                _ => None,
            }),
            Host::TextNode(t) => Ok(match name {
                "contains" => Some(V::Bool(matches!(arg(args, 0).host_kind(), Some(Host::TextNode(x)) if x == *t))),
                _ => None,
            }),
            Host::Location => Ok(match name {
                "toString" => Some(V::str(&self.env.url)),
                _ => None,
            }),
            other => self.special_method(other, this, name, args),
        }
    }

    fn classlist_method(&mut self, i: usize, name: &str, args: &[V]) -> R<Option<V>> {
        let cur = self.attr(i, "class").unwrap_or_default();
        let mut classes: Vec<String> = cur.split_whitespace().map(ToString::to_string).collect();
        let tok = if args.is_empty() { String::new() } else { self.to_str(&args[0])? };
        Ok(Some(match name {
            "contains" => V::Bool(classes.contains(&tok)),
            "add" | "remove" | "toggle" => {
                let had = classes.contains(&tok);
                let want = match name {
                    "add" => true,
                    "remove" => false,
                    _ => args.get(1).map_or(!had, V::truthy),
                };
                if want && !had {
                    classes.push(tok);
                } else if !want {
                    classes.retain(|c| *c != tok);
                }
                let joined = classes.join(" ");
                self.set_attr(i, "class", Some(joined));
                V::Bool(want)
            }
            "item" => {
                let n = self.to_num(&arg(args, 0))? as usize;
                classes.get(n).map_or(V::Null, |c| V::str(c))
            }
            "toString" => V::str(&cur),
            _ => return Ok(None),
        }))
    }

    fn window_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "getComputedStyle" => match arg(args, 0).element() {
                Some(i) => V::host(Host::Style(i)),
                None => return self.type_error("getComputedStyle needs an element").map(Some),
            },
            "matchMedia" => {
                let q = self.to_str(&arg(args, 0))?;
                let m = crate::css::MediaQueryList::parse(&q).matches(&self.env.media);
                V::object(vec![("matches", V::Bool(m)), ("media", V::str(&q))])
            }
            "getSelection" => V::host(Host::Selection),
            "eval" => {
                let src = self.to_str(&arg(args, 0))?;
                match self.engine.evaluate(self.env.page, &src) {
                    Ok(crate::substrate::Value::Str(s)) => V::str(&s),
                    Ok(crate::substrate::Value::Num(n)) => V::Num(n as f64),
                    Ok(crate::substrate::Value::Bool(b)) => V::Bool(b),
                    Ok(crate::substrate::Value::Null) => V::Null,
                    Ok(_) => return Err(Ctl::Unsupported("window.eval returning an object".into())),
                    Err(e) => return throw(self, "Error", &e).map(Some),
                }
            }
            "now" => V::Num(0.0),
            "focus" | "blur" | "scrollTo" | "scrollBy" | "scroll" => {
                if matches!(name, "scrollTo" | "scroll") {
                    let (x, y) = (self.to_num(&arg(args, 0))?, self.to_num(&arg(args, 1))?);
                    if x.is_finite() && y.is_finite() {
                        self.scroll_request = Some((x as i64, y as i64));
                        self.env.scroll = (x as i64, y as i64);
                    }
                }
                V::Undef
            }
            "setTimeout" | "requestAnimationFrame" | "clearTimeout" | "cancelAnimationFrame" | "addEventListener" | "removeEventListener" => {
                return Err(Ctl::Unsupported(format!("window.{name}: timers and listeners are not available to interpreted functions")));
            }
            _ => return Ok(None),
        }))
    }

    fn document_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        Ok(Some(match name {
            "getElementById" => {
                let id = self.to_str(&a0)?;
                self.with_doc(|d| d.get_element_by_id(&id)).flatten().map_or(V::Null, |i| self.elem(i))
            }
            "querySelector" => {
                let css = self.to_str(&a0)?;
                self.query(None, &css, false)?.first().map_or(V::Null, |&i| self.elem(i))
            }
            "querySelectorAll" => {
                let css = self.to_str(&a0)?;
                V::array(self.query(None, &css, true)?.into_iter().map(|i| self.elem(i)).collect())
            }
            "getElementsByTagName" => {
                let t = self.to_str(&a0)?;
                let list = if t == "*" {
                    self.query(None, "*", true)?
                } else {
                    self.with_doc(|d| d.get_elements_by_tag_name(&t)).unwrap_or_default()
                };
                V::array(list.into_iter().map(|i| self.elem(i)).collect())
            }
            "getElementsByClassName" => {
                let c = self.to_str(&a0)?;
                let css = c.split_whitespace().map(|x| format!(".{x}")).collect::<String>();
                V::array(self.query(None, &css, true)?.into_iter().map(|i| self.elem(i)).collect())
            }
            "elementFromPoint" | "elementsFromPoint" => {
                let (x, y) = (self.to_num(&a0)?, self.to_num(&arg(args, 1))?);
                let hit = self.hit_test(x, y);
                if name == "elementFromPoint" {
                    hit.map_or(V::Null, |i| self.elem(i))
                } else {
                    V::array(self.hit_stack(x, y).into_iter().map(|i| self.elem(i)).collect())
                }
            }
            "hasFocus" => V::Bool(true),
            "getSelection" => V::host(Host::Selection),
            "contains" => match a0.element() {
                Some(i) => V::Bool(self.is_connected(i)),
                None => V::Bool(false),
            },
            "getRootNode" => V::host(Host::Document),
            "addEventListener" | "removeEventListener" => {
                return Err(Ctl::Unsupported(format!("document.{name}: listeners are not available to interpreted functions")));
            }
            _ => return Ok(None),
        }))
    }

    /// Elements under the viewport point, innermost first (smallest box first, later wins ties).
    pub(super) fn hit_stack(&mut self, x: f64, y: f64) -> Vec<usize> {
        let (sx, sy) = self.env.scroll;
        let (px, py) = (x + sx as f64, y + sy as f64);
        let mut hits: Vec<ElementRect> = self
            .layout()
            .0
            .iter()
            .filter(|r| r.w > 0 && r.h > 0)
            .filter(|r| px >= r.x as f64 && px < (r.x + r.w) as f64 && py >= r.y as f64 && py < (r.y + r.h) as f64)
            .copied()
            .collect();
        hits.sort_by_key(|r| (r.w * r.h, std::cmp::Reverse(r.el_idx)));
        let visible: Vec<usize> = self
            .with_doc(|d| {
                hits.iter()
                    .filter(|r| crate::cdp::dom::styled_visible(d, r.el_idx))
                    .map(|r| r.el_idx)
                    .collect()
            })
            .unwrap_or_default();
        let mut out = visible;
        if let Some(root) = self.with_doc(|d| d.document_element).flatten() {
            if !out.contains(&root) {
                out.push(root);
            }
        }
        out
    }

    pub(super) fn hit_test(&mut self, x: f64, y: f64) -> Option<usize> {
        self.hit_stack(x, y).first().copied()
    }

    fn element_method(&mut self, i: usize, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        Ok(Some(match name {
            "getAttribute" => {
                let n = self.to_str(&a0)?.to_ascii_lowercase();
                self.attr(i, &n).map_or(V::Null, |v| V::str(&v))
            }
            "hasAttribute" => {
                let n = self.to_str(&a0)?.to_ascii_lowercase();
                V::Bool(self.attr(i, &n).is_some())
            }
            "getAttributeNames" => V::array(
                self.with_doc(|d| d.elements.get(i).map(|e| e.attributes.iter().map(|(k, _)| V::str(&k)).collect::<Vec<_>>()))
                    .flatten()
                    .unwrap_or_default(),
            ),
            "hasAttributes" => V::Bool(self.with_doc(|d| d.elements.get(i).is_some_and(|e| e.attributes.iter().next().is_some())).unwrap_or(false)),
            "setAttribute" => {
                let n = self.to_str(&a0)?.to_ascii_lowercase();
                let v = self.to_str(&arg(args, 1))?;
                self.set_attr(i, &n, Some(v));
                V::Undef
            }
            "removeAttribute" => {
                let n = self.to_str(&a0)?.to_ascii_lowercase();
                self.set_attr(i, &n, None);
                V::Undef
            }
            "querySelector" => {
                let css = self.to_str(&a0)?;
                self.query(Some(i), &css, false)?.first().map_or(V::Null, |&e| self.elem(e))
            }
            "querySelectorAll" => {
                let css = self.to_str(&a0)?;
                V::array(self.query(Some(i), &css, true)?.into_iter().map(|e| self.elem(e)).collect())
            }
            "getElementsByTagName" => {
                let t = self.to_str(&a0)?;
                V::array(self.query(Some(i), &t, true)?.into_iter().map(|e| self.elem(e)).collect())
            }
            "matches" => {
                let css = self.to_str(&a0)?;
                V::Bool(self.matches_css(i, &css)?)
            }
            "closest" => {
                let css = self.to_str(&a0)?;
                let mut cur = Some(i);
                let mut found = V::Null;
                while let Some(e) = cur {
                    if self.matches_css(e, &css)? {
                        found = self.elem(e);
                        break;
                    }
                    cur = self.parent_of(e);
                }
                found
            }
            "contains" => match a0.host_kind() {
                Some(Host::Element(o)) => {
                    let mut cur = Some(o);
                    let mut yes = false;
                    while let Some(e) = cur {
                        if e == i {
                            yes = true;
                            break;
                        }
                        cur = self.parent_of(e);
                    }
                    V::Bool(yes)
                }
                Some(Host::TextNode(t)) => {
                    let p = self.with_doc(|d| d.nodes.get(t).and_then(|n| n.parent)).flatten();
                    let mut cur = p;
                    let mut yes = false;
                    while let Some(e) = cur {
                        if e == i {
                            yes = true;
                            break;
                        }
                        cur = self.parent_of(e);
                    }
                    V::Bool(yes)
                }
                _ => V::Bool(false),
            },
            "getRootNode" => V::host(Host::Document),
            "getBoundingClientRect" => self.rect_object(i),
            "getClientRects" => V::array(vec![self.rect_object(i)]),
            "checkVisibility" => V::Bool(self.is_visible(i)),
            "getAnimations" | "getElementsByClassName" => V::array(vec![]),
            "focus" => {
                let page = self.env.page;
                self.engine.focus_element(page, i).map_err(|e| Ctl::Throw(self.make_error("Error", &e)))?;
                V::Undef
            }
            "blur" => {
                let page = self.env.page;
                self.engine.blur_element(page, i).map_err(|e| Ctl::Throw(self.make_error("Error", &e)))?;
                V::Undef
            }
            "select" => {
                self.selection_request = Some(Some(i));
                V::Undef
            }
            "setSelectionRange" => V::Undef,
            "scrollIntoView" | "scrollIntoViewIfNeeded" => {
                if let Some(r) = self.rect_of(i) {
                    self.scroll_request = Some((self.env.scroll.0, r.y.max(0)));
                    self.env.scroll.1 = r.y.max(0);
                }
                V::Undef
            }
            "dispatchEvent" => {
                let ty = self.to_str(&a0.own("type").unwrap_or(V::Undef))?;
                let bubbles = a0.own("bubbles").is_some_and(|b| b.truthy());
                let page = self.env.page;
                self.engine
                    .dispatch_dom_event(page, i, &ty, bubbles, Vec::new())
                    .map_err(|e| Ctl::Throw(self.make_error("Error", &e)))?;
                self.layout = None;
                V::Bool(true)
            }
            "toString" => V::str(&self.host_to_string(&Host::Element(i))),
            "click" | "addEventListener" | "removeEventListener" | "remove" | "appendChild" | "insertBefore" | "cloneNode" | "setPointerCapture" | "releasePointerCapture" | "attachShadow" => {
                return Err(Ctl::Unsupported(format!("element.{name}() is not available to interpreted functions")));
            }
            _ => {
                let _ = this;
                return Ok(None);
            }
        }))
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
