//! DOM mutation for interpreted scripts: creating, inserting, removing and cloning nodes, and the HTML setters.

use super::eval::*;
use super::host::arg;
use super::value::*;
use crate::dom::{ChildRef, Document};

const FRAGMENT: &str = "#document-fragment";

fn parent_of_node(d: &Document, c: ChildRef) -> Option<usize> {
    match c {
        ChildRef::Element(e) => d.elements.get(e).and_then(|x| x.node.parent),
        ChildRef::Text(t) => d.nodes.get(t).and_then(|x| x.parent),
    }
}

fn set_connected(d: &mut Document, c: ChildRef, connected: bool) {
    match c {
        ChildRef::Element(e) => {
            let kids = d
                .elements
                .get(e)
                .map(|x| x.node.children.clone())
                .unwrap_or_default();
            if let Some(x) = d.elements.get_mut(e) {
                x.node.connected = connected;
                let id = x.attr("id").map(str::to_string);
                if let Some(id) = id.filter(|i| !i.is_empty()) {
                    if connected {
                        d.id_map.put(id, e);
                    } else if d.id_map.get(&id).copied() == Some(e) {
                        d.id_map.remove(&id);
                    }
                }
            }
            for k in kids {
                set_connected(d, k, connected);
            }
        }
        ChildRef::Text(t) => {
            if let Some(n) = d.nodes.get_mut(t) {
                n.connected = connected;
            }
        }
    }
}

fn is_attached(d: &Document, mut cur: usize) -> bool {
    loop {
        if d.document_element == Some(cur) {
            return true;
        }
        match d.elements.get(cur).and_then(|e| e.node.parent) {
            Some(p) => cur = p,
            None => return false,
        }
    }
}

/// Take `c` out of its parent's child list.
pub(super) fn detach(d: &mut Document, c: ChildRef) {
    if let Some(p) = parent_of_node(d, c) {
        if let Some(pe) = d.elements.get_mut(p) {
            pe.node.children.retain(|x| *x != c);
        }
    }
    match c {
        ChildRef::Element(e) => {
            if let Some(x) = d.elements.get_mut(e) {
                x.node.parent = None;
            }
        }
        ChildRef::Text(t) => {
            if let Some(x) = d.nodes.get_mut(t) {
                x.parent = None;
            }
        }
    }
    set_connected(d, c, false);
}

/// Insert `c` under `parent` at `index` (the end when `None`), moving it out of any former parent.
pub(super) fn insert_at(d: &mut Document, parent: usize, index: Option<usize>, c: ChildRef) {
    detach(d, c);
    let Some(pe) = d.elements.get_mut(parent) else {
        return;
    };
    let at = index
        .unwrap_or(pe.node.children.len())
        .min(pe.node.children.len());
    pe.node.children.insert(at, c);
    match c {
        ChildRef::Element(e) => {
            if let Some(x) = d.elements.get_mut(e) {
                x.node.parent = Some(parent);
            }
        }
        ChildRef::Text(t) => {
            if let Some(x) = d.nodes.get_mut(t) {
                x.parent = Some(parent);
            }
        }
    }
    let attached = is_attached(d, parent);
    set_connected(d, c, attached);
}

fn index_in(d: &Document, parent: usize, c: ChildRef) -> Option<usize> {
    d.elements
        .get(parent)?
        .node
        .children
        .iter()
        .position(|x| *x == c)
}

fn clone_deep(d: &mut Document, c: ChildRef, deep: bool) -> ChildRef {
    match c {
        ChildRef::Text(t) => {
            let (v, ty, name) = d
                .nodes
                .get(t)
                .map(|n| {
                    (
                        format!("{}{}{}", n.ws_lead, n.node_value, n.ws_trail),
                        n.node_type,
                        n.node_name.clone(),
                    )
                })
                .unwrap_or((
                    String::new(),
                    crate::dom::NodeType::Text,
                    "#text".to_string(),
                ));
            let n = d.create_text_node(&v);
            if let Some(x) = d.nodes.get_mut(n) {
                x.connected = false;
                // a cloned comment is a comment
                x.node_type = ty;
                x.node_name = name;
            }
            ChildRef::Text(n)
        }
        ChildRef::Element(e) => {
            let (tag, attrs, ns, kids, xml, live) = {
                let src = &d.elements[e];
                (
                    src.tag_name.clone(),
                    src.attrs()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect::<Vec<_>>(),
                    src.namespace_uri.clone(),
                    src.node.children.clone(),
                    src.xml,
                    // a control's value and checkedness are copied by `cloneNode`; an option's selectedness is not
                    src.live.clone().map(|mut l| {
                        l.selected = None;
                        l.no_default = false;
                        l
                    }),
                )
            };
            let n = d.create_element(&tag);
            {
                let el = &mut d.elements[n];
                el.node.connected = false;
                el.namespace_uri = ns;
                el.xml = xml;
                el.live = live;
                for (k, v) in &attrs {
                    el.set_attr(k, v);
                }
                el.parse_class_attr();
            }
            if deep {
                for k in kids {
                    let copy = clone_deep(d, k, true);
                    let at = d.elements[n].node.children.len();
                    insert_at(d, n, Some(at), copy);
                }
            }
            ChildRef::Element(n)
        }
    }
}

impl Interp<'_> {
    pub(super) fn child_ref_of(v: &V) -> Option<ChildRef> {
        match v.host_kind()? {
            Host::Element(e) => Some(ChildRef::Element(e)),
            Host::TextNode(t) => Some(ChildRef::Text(t)),
            _ => None,
        }
    }

    pub(super) fn create_element_node(&mut self, tag: &str) -> V {
        let tag = tag.to_ascii_lowercase();
        let i = self
            .mutate(|d| {
                let i = d.create_element(&tag);
                d.elements[i].node.connected = false;
                i
            })
            .unwrap_or(0);
        V::host(Host::Element(i))
    }

    pub(super) fn create_text_node_v(&mut self, text: &str) -> V {
        let t = self
            .mutate(|d| {
                let t = d.create_text_node(text);
                d.nodes[t].connected = false;
                t
            })
            .unwrap_or(0);
        V::host(Host::TextNode(t))
    }

    /// Replace the text of text node `t`.
    pub(super) fn set_text_data(&mut self, t: usize, s: String) {
        self.dom_note(super::world::DomEv::Char(t));
        if !self.w().observers.is_empty() {
            let old = self
                .with_doc(|d| d.nodes.get(t).map(|n| n.node_value.clone()))
                .flatten()
                .unwrap_or_default();
            if old != s {
                self.log_mut(super::world::Logged::Char(t, old));
            }
        }
        self.mutate(|d| {
            if let Some(n) = d.nodes.get_mut(t) {
                n.node_value = s;
            }
        });
    }

    pub(super) fn create_fragment(&mut self) -> V {
        let v = self.create_element_node(FRAGMENT);
        v
    }

    pub(super) fn is_fragment(&self, e: usize) -> bool {
        self.tag(e) == FRAGMENT
    }

    fn hierarchy_check(&self, parent: usize, child: ChildRef) -> R<()> {
        if let ChildRef::Element(c) = child {
            let cyc = self
                .with_doc(|d| {
                    let mut cur = Some(parent);
                    while let Some(p) = cur {
                        if p == c {
                            return true;
                        }
                        cur = d.elements.get(p).and_then(|e| e.node.parent);
                    }
                    false
                })
                .unwrap_or(false);
            if cyc {
                return throw(
                    self,
                    "HierarchyRequestError",
                    "The new child element contains the parent.",
                );
            }
        }
        Ok(())
    }

    /// `parent.insertBefore(node, reference)`; `appendChild` is the `None` case.
    pub(super) fn dom_insert(&mut self, parent: usize, node: &V, before: Option<&V>) -> R<V> {
        let Some(child) = Self::child_ref_of(node) else {
            return self.type_error(
                "Failed to execute 'appendChild' on 'Node': parameter 1 is not of type 'Node'.",
            );
        };
        self.hierarchy_check(parent, child)?;
        let anchor = before.and_then(Self::child_ref_of);
        if let ChildRef::Element(e) = child {
            if self.is_fragment(e) {
                let kids = self
                    .with_doc(|d| d.elements.get(e).map(|x| x.node.children.clone()))
                    .flatten()
                    .unwrap_or_default();
                for k in kids {
                    self.insert_one(parent, k, anchor);
                }
                return Ok(node.clone());
            }
        }
        self.insert_one(parent, child, anchor);
        Ok(node.clone())
    }

    /// Keep an edit for the DOM domain (the log is bounded: nobody may be listening).
    pub(super) fn dom_note(&mut self, e: super::world::DomEv) {
        let log = &mut self.w().dom_log;
        if log.len() < 4096 {
            log.push(e);
        }
    }

    fn insert_one(&mut self, parent: usize, child: ChildRef, anchor: Option<ChildRef>) {
        self.detach_logged(child);
        self.mutate(|d| {
            let at = anchor.and_then(|a| index_in(d, parent, a));
            insert_at(d, parent, at, child);
        });
        self.dom_note(super::world::DomEv::Child(parent, Some(child), None));
        if !self.w().observers.is_empty() {
            self.log_mut(super::world::Logged::Child(parent, Some(child), None));
        }
        if let ChildRef::Element(e) = child {
            if self
                .with_doc(|d| d.elements.get(e).is_some_and(|x| x.node.connected))
                .unwrap_or(false)
            {
                self.ce_connection_change(e, true);
                self.maybe_run_script(e);
                self.maybe_load_link(e);
            }
        }
    }

    /// A `<script>` element that has just become part of the document runs once: its text, or the body of its `src`
    /// (`load` or `error` follows on the element). Scripts parsed from `innerHTML` never get here.
    fn maybe_run_script(&mut self, e: usize) {
        let info = self.with_doc(|d| {
            let el = d.elements.get(e)?;
            if !el.tag_name.eq_ignore_ascii_case("script") {
                return None;
            }
            let attr = |n: &str| {
                el.attributes
                    .iter()
                    .find(|(k, _)| k.as_ref() as &str == n)
                    .map(|(_, v)| v.to_string())
            };
            Some((
                attr("type"),
                attr("src"),
                attr("nonce"),
                super::host::text_content(d, e),
            ))
        });
        let Some((ty, src, nonce, text)) = info.flatten() else {
            return;
        };
        if self
            .get_expando(&super::world::Tgt::Element(e), "%started")
            .is_some()
        {
            return;
        }
        if ty
            .as_deref()
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("module"))
        {
            self.run_inserted_module(e, src, nonce, text);
            return;
        }
        let js = match ty.as_deref().map(|t| t.trim().to_ascii_lowercase()) {
            None => true,
            Some(t) => {
                t.is_empty()
                    || matches!(
                        t.as_str(),
                        "text/javascript"
                            | "application/javascript"
                            | "text/ecmascript"
                            | "application/ecmascript"
                            | "text/jscript"
                            | "text/livescript"
                    )
            }
        };
        if !js || (src.is_none() && text.trim().is_empty()) {
            return;
        }
        self.set_expando(super::world::Tgt::Element(e), "%started", V::Bool(true));
        let (code, failed) = match src.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(s) => {
                let target = crate::cdp::input::resolve_url(&self.env.url, s);
                if !self
                    .engine
                    .csp_allows_external_script(self.env.page, &target, nonce.as_deref())
                {
                    return;
                }
                match self.fetch_script_text(s) {
                    Some(code) => (code, false),
                    None => (String::new(), true),
                }
            }
            None => {
                if !self
                    .engine
                    .csp_allows_inline_script(self.env.page, nonce.as_deref(), &text)
                {
                    return;
                }
                (text, false)
            }
        };
        if !failed {
            if let Ok(program) = super::parse::parse_program(&code) {
                let scope = self.global.clone();
                // the stack nests: a script inserted by another one runs inside it, and the outer one is current again
                // once the inner one is done
                self.w().script_stack.push(Some(e));
                let ran = self.run_script(&program, &scope).map(|_| ());
                self.w().script_stack.pop();
                let r = ran.and_then(|()| self.drain_jobs());
                if let Err(c) = r {
                    let m = super::failure_text(self, c);
                    self.engine.report_script_error(self.env.page, m);
                }
            }
        }
        let ev = self.make_event(if failed { "error" } else { "load" }, false, false, vec![]);
        ev.set_own("isTrusted", V::Bool(true));
        let _ = self.dispatch_event_world(super::world::Tgt::Element(e), &ev);
    }

    /// A `<link rel="stylesheet" href>` that has just become part of the document: the stylesheet is fetched (CSP
    /// checked on every hop, bounded by a deadline) and stored on the document (`Document::linked_styles`), then `load`
    /// (or `error`: a failed request, a non-2xx status, a scheme that is not http or https) fires on the element. Page
    /// code waits for it (Vite's preload helper does, before it runs a route's module). Layout, computed style and
    /// `document.styleSheets` all read the stored text; a sheet disabled, alternate or non-CSS is stored unapplied.
    fn maybe_load_link(&mut self, e: usize) {
        let noscript_inert = !self
            .engine
            .page_env(self.env.page)
            .is_some_and(|env| env.scripts_disabled);
        let info = self.with_doc(|d| {
            if d.is_inert(e, noscript_inert) {
                return None;
            }
            d.elements.get(e).and_then(|el| el.style_sheet_link())
        });
        let Some(meta) = info.flatten() else {
            return;
        };
        if self
            .get_expando(&super::world::Tgt::Element(e), "%started")
            .is_some()
        {
            return;
        }
        self.set_expando(super::world::Tgt::Element(e), "%started", V::Bool(true));
        let target = crate::cdp::input::resolve_url(&self.env.url, &meta.href);
        let css = if target.starts_with("http://") || target.starts_with("https://") {
            let deadline = std::time::Instant::now() + crate::engine::STYLE_SHEET_TIMEOUT;
            self.engine
                .fetch_stylesheet(self.env.page, &self.env.url, &target, deadline)
        } else {
            None
        };
        let loaded = css.is_some();
        if let Some(text) = css {
            self.mutate(|d| {
                d.linked_styles
                    .push((e, crate::dom::LinkedStyle { css: text, meta }))
            });
        }
        let ev = self.make_event(if loaded { "load" } else { "error" }, false, false, vec![]);
        ev.set_own("isTrusted", V::Bool(true));
        let _ = self.dispatch_event_world(super::world::Tgt::Element(e), &ev);
        let _ = self.drain_jobs();
    }

    /// A `<script type="module">` that has just become part of the document: its module (and what it imports) runs, and
    /// `load` or `error` follows on the element. Module code sees `document.currentScript === null`.
    fn run_inserted_module(
        &mut self,
        e: usize,
        src: Option<String>,
        nonce: Option<String>,
        text: String,
    ) {
        if src.is_none() && text.trim().is_empty() {
            return;
        }
        self.set_expando(super::world::Tgt::Element(e), "%started", V::Bool(true));
        let doc_url = self.env.url.split('#').next().unwrap_or("").to_string();
        let ran = match src.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(s) => {
                let target = crate::cdp::input::resolve_url(&self.env.url, s);
                let target = target.split('#').next().unwrap_or(&target).to_string();
                if !self
                    .engine
                    .csp_allows_external_script(self.env.page, &target, nonce.as_deref())
                {
                    return;
                }
                self.w().script_stack.push(None);
                let r = self.run_module_script(&target, &target, None);
                self.w().script_stack.pop();
                r
            }
            None => {
                if !self
                    .engine
                    .csp_allows_inline_script(self.env.page, nonce.as_deref(), &text)
                {
                    return;
                }
                let k = self.w().inline_modules;
                self.w().inline_modules += 1;
                self.w().script_stack.push(None);
                let r =
                    self.run_module_script(&format!("{doc_url}#module-{k}"), &doc_url, Some(&text));
                self.w().script_stack.pop();
                r
            }
        };
        let failed = ran.is_err();
        let r = ran.and_then(|()| self.drain_jobs());
        if let Err(c) = r {
            let m = super::failure_text(self, c);
            self.engine.report_script_error(self.env.page, m);
        }
        let ev = self.make_event(if failed { "error" } else { "load" }, false, false, vec![]);
        ev.set_own("isTrusted", V::Bool(true));
        let _ = self.dispatch_event_world(super::world::Tgt::Element(e), &ev);
    }

    /// The text of a script file, fetched now.
    pub(super) fn fetch_script_text(&mut self, src: &str) -> Option<String> {
        self.fetch_resource_text(src, "Script")
    }

    /// The text of a subresource (`Script`, `Stylesheet`), fetched now through the page's network context.
    fn fetch_resource_text(&mut self, src: &str, resource_type: &'static str) -> Option<String> {
        let req = self
            .build_request(&V::str(src), &V::Undef, resource_type)
            .ok()?;
        if !req.url.starts_with("http://") && !req.url.starts_with("https://") {
            return None;
        }
        match self.engine.net_fetch(&req) {
            Ok(f) if f.status < 400 => Some(String::from_utf8_lossy(&f.body).into_owned()),
            _ => None,
        }
    }

    /// Detach `child` from its parent, noting the removal for any `MutationObserver`.
    fn detach_logged(&mut self, child: ChildRef) {
        let from = self.with_doc(|d| parent_of_node(d, child)).flatten();
        self.mutate(|d| detach(d, child));
        if let ChildRef::Element(e) = child {
            self.ce_connection_change(e, false);
        }
        if let Some(p) = from {
            self.dom_note(super::world::DomEv::Child(p, None, Some(child)));
            if !self.w().observers.is_empty() {
                self.log_mut(super::world::Logged::Child(p, None, Some(child)));
            }
        }
    }

    pub(super) fn dom_remove_child(&mut self, parent: usize, node: &V) -> R<V> {
        let Some(child) = Self::child_ref_of(node) else {
            return self.type_error(
                "Failed to execute 'removeChild' on 'Node': parameter 1 is not of type 'Node'.",
            );
        };
        let is_child = self
            .with_doc(|d| parent_of_node(d, child) == Some(parent))
            .unwrap_or(false);
        if !is_child {
            return throw(
                self,
                "NotFoundError",
                "The node to be removed is not a child of this node.",
            );
        }
        self.detach_logged(child);
        Ok(node.clone())
    }

    pub(super) fn dom_remove_self(&mut self, node: &V) {
        if let Some(c) = Self::child_ref_of(node) {
            self.detach_logged(c);
        }
    }

    pub(super) fn dom_replace_child(&mut self, parent: usize, new: &V, old: &V) -> R<V> {
        let Some(old_ref) = Self::child_ref_of(old) else {
            return self.type_error(
                "Failed to execute 'replaceChild' on 'Node': parameter 2 is not of type 'Node'.",
            );
        };
        let next = self
            .with_doc(|d| {
                let i = index_in(d, parent, old_ref)?;
                d.elements.get(parent)?.node.children.get(i + 1).copied()
            })
            .flatten();
        self.dom_remove_child(parent, old)?;
        let anchor = next.map(|c| match c {
            ChildRef::Element(e) => V::host(Host::Element(e)),
            ChildRef::Text(t) => V::host(Host::TextNode(t)),
        });
        self.dom_insert(parent, new, anchor.as_ref())?;
        Ok(old.clone())
    }

    pub(super) fn dom_clone(&mut self, node: &V, deep: bool) -> V {
        let Some(c) = Self::child_ref_of(node) else {
            return V::Null;
        };
        match self.mutate(|d| clone_deep(d, c, deep)) {
            Some(ChildRef::Element(e)) => V::host(Host::Element(e)),
            Some(ChildRef::Text(t)) => V::host(Host::TextNode(t)),
            None => V::Null,
        }
    }

    /// `el.innerHTML = html`.
    pub(super) fn set_inner_html_v(&mut self, i: usize, html: &str) {
        let base = self.env.url.clone();
        self.mutate(|d| {
            let kids = d
                .elements
                .get(i)
                .map(|e| e.node.children.clone())
                .unwrap_or_default();
            for k in kids {
                detach(d, k);
            }
            let before = crate::engine::append_html(d, i, html, &base);
            let _ = before;
            let attached = is_attached(d, i);
            let now = d
                .elements
                .get(i)
                .map(|e| e.node.children.clone())
                .unwrap_or_default();
            for k in now {
                set_connected(d, k, attached);
            }
        });
    }

    /// `el.outerHTML = html`.
    pub(super) fn set_outer_html_v(&mut self, i: usize, html: &str) {
        let base = self.env.url.clone();
        self.mutate(|d| {
            crate::engine::replace_with_html(d, i, html, &base);
        });
    }

    /// `el.insertAdjacentHTML(position, html)`.
    pub(super) fn insert_adjacent_html(&mut self, i: usize, position: &str, html: &str) -> R<()> {
        let base = self.env.url.clone();
        let pos = position.to_ascii_lowercase();
        let parent = match pos.as_str() {
            "beforebegin" | "afterend" => self.parent_of(i),
            "afterbegin" | "beforeend" => Some(i),
            _ => return throw(self, "SyntaxError", "The value provided is not one of 'beforebegin', 'afterbegin', 'beforeend', or 'afterend'."),
        };
        let Some(parent) = parent else { return Ok(()) };
        self.mutate(|d| {
            let before = crate::engine::append_html(d, parent, html, &base);
            let tail = d.elements[parent].node.children.split_off(before);
            let at = match pos.as_str() {
                "afterbegin" => 0,
                "beforebegin" => index_in(d, parent, ChildRef::Element(i)).unwrap_or(before),
                "afterend" => index_in(d, parent, ChildRef::Element(i)).map_or(before, |x| x + 1),
                _ => before,
            };
            let kids = &mut d.elements[parent].node.children;
            let at = at.min(kids.len());
            for (n, c) in tail.into_iter().enumerate() {
                kids.insert(at + n, c);
            }
            let attached = is_attached(d, parent);
            let all = d.elements[parent].node.children.clone();
            for c in all {
                set_connected(d, c, attached);
            }
        });
        Ok(())
    }

    /// `append` / `prepend` / `before` / `after` / `replaceWith`: nodes or strings.
    pub(super) fn dom_variadic(&mut self, i: usize, name: &str, args: &[V]) -> R<()> {
        let mut nodes = Vec::new();
        for a in args {
            if Self::child_ref_of(a).is_some() {
                nodes.push(a.clone());
            } else {
                let s = self.to_str(a)?;
                nodes.push(self.create_text_node_v(&s));
            }
        }
        let me = V::host(Host::Element(i));
        match name {
            "append" => {
                for n in &nodes {
                    self.dom_insert(i, n, None)?;
                }
            }
            "prepend" => {
                let first = self
                    .with_doc(|d| {
                        d.elements
                            .get(i)
                            .and_then(|e| e.node.children.first().copied())
                    })
                    .flatten();
                let anchor = first.map(|c| match c {
                    ChildRef::Element(e) => V::host(Host::Element(e)),
                    ChildRef::Text(t) => V::host(Host::TextNode(t)),
                });
                for n in &nodes {
                    self.dom_insert(i, n, anchor.as_ref())?;
                }
            }
            "before" | "after" | "replaceWith" => {
                let Some(p) = self.parent_of(i) else {
                    return Ok(());
                };
                let anchor = if name == "before" {
                    Some(me.clone())
                } else {
                    let sib = self.sibling(i, 1, false);
                    if matches!(sib, V::Null) {
                        None
                    } else {
                        Some(sib)
                    }
                };
                for n in &nodes {
                    self.dom_insert(p, n, anchor.as_ref())?;
                }
                if name == "replaceWith" {
                    self.dom_remove_self(&me);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Methods of an element that change the tree. `None` when `name` is not one of them.
    pub(super) fn element_dom_method(
        &mut self,
        i: usize,
        this: &V,
        name: &str,
        args: &[V],
    ) -> R<Option<V>> {
        if name == "attachShadow" {
            return self.dom_extra_element_method(i, name, args);
        }
        if name == "getElementById" && self.tag(i) == FRAGMENT {
            let id = self.to_str(&arg(args, 0))?;
            let esc = id.replace('\\', "\\\\").replace('"', "\\\"");
            let found = self.query(Some(i), &format!("[id=\"{esc}\"]"), false)?;
            return Ok(Some(found.first().map_or(V::Null, |&e| self.elem(e))));
        }
        let a0 = arg(args, 0);
        Ok(Some(match name {
            "appendChild" => self.dom_insert(i, &a0, None)?,
            "insertBefore" => {
                let r = arg(args, 1);
                self.dom_insert(i, &a0, if r.is_nullish() { None } else { Some(&r) })?
            }
            "removeChild" => self.dom_remove_child(i, &a0)?,
            "replaceChild" => self.dom_replace_child(i, &a0, &arg(args, 1))?,
            // `select.add(option, before?)`: `before` is an option or its index
            "add" if self.tag(i) == "select" => {
                let r = arg(args, 1);
                let before = match &r {
                    V::Num(n) => self
                        .with_doc(|d| crate::engine::select_options(d, i))
                        .and_then(|o| o.get(*n as usize).copied())
                        .map(|o| self.elem(o)),
                    r if r.is_nullish() => None,
                    r => Some(r.clone()),
                };
                self.dom_insert(i, &a0, before.as_ref())?;
                V::Undef
            }
            // `select.remove(index)` takes out one option; without an argument it is `ChildNode.remove`
            "remove" if self.tag(i) == "select" && !args.is_empty() => {
                let n = self.to_num(&a0)?;
                let opt = self
                    .with_doc(|d| crate::engine::select_options(d, i))
                    .and_then(|o| {
                        if n >= 0.0 {
                            o.get(n as usize).copied()
                        } else {
                            None
                        }
                    });
                if let Some(o) = opt {
                    let node = self.elem(o);
                    self.dom_remove_self(&node);
                }
                V::Undef
            }
            "remove" => {
                self.dom_remove_self(this);
                V::Undef
            }
            "cloneNode" => self.dom_clone(this, a0.truthy()),
            "append" | "prepend" | "before" | "after" | "replaceWith" => {
                self.dom_variadic(i, name, args)?;
                V::Undef
            }
            "insertAdjacentHTML" => {
                let pos = self.to_str(&a0)?;
                let html = self.to_str(&arg(args, 1))?;
                self.insert_adjacent_html(i, &pos, &html)?;
                V::Undef
            }
            "insertAdjacentElement" => {
                let pos = self.to_str(&a0)?.to_ascii_lowercase();
                let node = arg(args, 1);
                match pos.as_str() {
                    "beforebegin" => self.dom_variadic(i, "before", &[node.clone()])?,
                    "afterend" => self.dom_variadic(i, "after", &[node.clone()])?,
                    "afterbegin" => self.dom_variadic(i, "prepend", &[node.clone()])?,
                    _ => self.dom_variadic(i, "append", &[node.clone()])?,
                }
                node
            }
            "hasChildNodes" => V::Bool(
                self.with_doc(|d| {
                    d.elements
                        .get(i)
                        .is_some_and(|e| !e.node.children.is_empty())
                })
                .unwrap_or(false),
            ),
            "show" | "showModal" | "close" | "requestClose" => {
                match self.dialog_method(i, name, args)? {
                    Some(v) => v,
                    None => return Ok(None),
                }
            }
            "animate" => self.element_animate(i, args),
            "getAnimations" => self.element_animations(i),
            "computedStyleMap" => self.computed_style_map(i),
            "toggleAttribute" => {
                let n = self.to_str(&a0)?;
                let n = self.attr_key(i, &n);
                let has = self.content_attr(i, &n).is_some();
                let want = args.get(1).map_or(!has, V::truthy);
                self.set_attr(i, &n, if want { Some(String::new()) } else { None });
                V::Bool(want)
            }
            _ => return Ok(None),
        }))
    }

    /// Methods of `document` that make nodes.
    pub(super) fn document_dom_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        Ok(Some(match name {
            "createElement" | "createElementNS" => {
                let tag = self.to_str(&if name == "createElementNS" {
                    arg(args, 1)
                } else {
                    a0.clone()
                })?;
                let el = if name == "createElementNS" {
                    self.create_element_ns(&a0, &tag)
                } else {
                    self.create_element_node(&tag)
                };
                if let Some(Host::Element(i)) = el.host_kind() {
                    self.ce_upgrade_if_defined(i)?;
                }
                el
            }
            "createTextNode" => {
                let s = self.to_str(&a0)?;
                self.create_text_node_v(&s)
            }
            "createDocumentFragment" => self.create_fragment(),
            "startViewTransition" => self.start_view_transition(args)?,
            "createComment" => {
                // a comment is a text-arena node flagged as one: `nodeType` 8, `instanceof Comment`, serialised `<!--…-->`
                let s = self.to_str(&a0)?;
                let v = self.create_text_node_v(&s);
                if let Some(Host::TextNode(t)) = v.host_kind() {
                    self.mutate(|d| {
                        d.nodes[t].node_type = crate::dom::NodeType::Comment;
                        d.nodes[t].node_name = "#comment".to_string();
                    });
                }
                v
            }
            "createEvent" => self.make_event("", false, false, vec![]),
            "createTreeWalker" => self.create_walker(args, false)?,
            "createNodeIterator" => self.create_walker(args, true)?,
            "createRange" => self.create_range(),
            "importNode" => {
                let deep = args.get(1).is_some_and(V::truthy);
                self.dom_clone(&a0, deep)
            }
            "adoptNode" => {
                self.dom_remove_self(&a0);
                if let Some(Host::Element(i)) = a0.host_kind() {
                    self.set_expando(super::world::Tgt::Element(i), "%owner", V::Undef);
                }
                a0
            }
            _ => return Ok(None),
        }))
    }

    /// `el.style.prop = value`: rewrite the element's `style` attribute.
    pub(super) fn style_set(&mut self, i: usize, key: &str, v: V) -> R<()> {
        let value = if v.is_nullish() {
            String::new()
        } else {
            self.to_str(&v)?
        };
        if key == "cssText" {
            self.set_attr(i, "style", Some(value));
            return Ok(());
        }
        let prop = super::host::camel_to_kebab(key);
        self.style_update(i, &prop, if value.is_empty() { None } else { Some(value) });
        Ok(())
    }

    /// The declarations of the element's `style` attribute, in order: what `el.style` reads.
    pub(super) fn inline_decls(&self, i: usize) -> Vec<(String, String)> {
        self.attr(i, "style")
            .unwrap_or_default()
            .split(';')
            .filter_map(|d| {
                let (k, v) = d.split_once(':')?;
                Some((k.trim().to_ascii_lowercase(), v.trim().to_string()))
            })
            .collect()
    }

    pub(super) fn style_update(&mut self, i: usize, prop: &str, value: Option<String>) {
        let mut decls = self.inline_decls(i);
        decls.retain(|(k, _)| k != prop);
        if let Some(v) = value {
            decls.push((prop.to_string(), v));
        }
        let text = decls
            .iter()
            .map(|(k, v)| format!("{k}: {v};"))
            .collect::<Vec<_>>()
            .join(" ");
        self.set_attr(i, "style", if text.is_empty() { None } else { Some(text) });
    }
}
