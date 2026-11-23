//! Tree walkers, node iterators, ranges, shadow roots, template contents, `DOMParser` and `customElements`.

use super::eval::*;
use super::host::arg;
use super::value::*;
use super::world::Tgt;

fn kids(it: &Interp, n: &V) -> Vec<V> {
    match n.host_kind() {
        Some(Host::Element(i)) => it.child_nodes(i),
        _ => Vec::new(),
    }
}

fn parent(it: &Interp, n: &V) -> Option<V> {
    match n.host_kind() {
        Some(Host::Element(i)) => it.parent_of(i).map(|p| it.elem(p)),
        Some(Host::TextNode(t)) => it
            .with_doc(|d| d.nodes.get(t).and_then(|x| x.parent))
            .flatten()
            .map(|p| it.elem(p)),
        _ => None,
    }
}

fn node_type(n: &V) -> u32 {
    match n.host_kind() {
        Some(Host::Element(_)) => 1,
        Some(Host::TextNode(_)) => 3,
        Some(Host::Document) => 9,
        _ => 0,
    }
}

fn same(a: &V, b: &V) -> bool {
    match (a.host_kind(), b.host_kind()) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

impl Interp<'_> {
    pub(super) fn shadow_root_of(&mut self, i: usize) -> Option<V> {
        let open = matches!(self.get_expando(&Tgt::Element(i), "%shadow_mode"), Some(V::Str(m)) if &*m == "open");
        if open {
            self.get_expando(&Tgt::Element(i), "%shadow")
        } else {
            None
        }
    }

    /// DOM methods of this module on `element`.
    pub(super) fn dom_extra_element_method(
        &mut self,
        i: usize,
        name: &str,
        args: &[V],
    ) -> R<Option<V>> {
        Ok(Some(match name {
            "attachShadow" => {
                if self.get_expando(&Tgt::Element(i), "%shadow").is_some() {
                    return throw(self, "NotSupportedError", "Shadow root cannot be created on a host which already hosts a shadow tree.").map(Some);
                }
                let mode = match arg(args, 0).own("mode") {
                    Some(m) => self.to_str(&m)?,
                    None => return self.type_error("Failed to execute 'attachShadow' on 'Element': The provided value is not a ShadowRootInit.").map(Some),
                };
                let frag = self.create_fragment();
                self.set_expando(Tgt::Element(i), "%shadow", frag.clone());
                self.set_expando(Tgt::Element(i), "%shadow_mode", V::str(&mode));
                if let Some(fi) = frag.element() {
                    self.set_expando(Tgt::Element(fi), "host", self.elem(i));
                    self.set_expando(Tgt::Element(fi), "mode", V::str(&mode));
                }
                frag
            }
            _ => return Ok(None),
        }))
    }

    /// `template.content`: the parsed children, moved into a fragment on first use.
    pub(super) fn template_content(&mut self, i: usize) -> V {
        if let Some(f) = self.get_expando(&Tgt::Element(i), "%content") {
            return f;
        }
        let frag = self.create_fragment();
        for k in self.child_nodes(i) {
            let _ = self.dom_insert(frag.element().unwrap_or(0), &k, None);
        }
        self.set_expando(Tgt::Element(i), "%content", frag.clone());
        frag
    }

    /// `document.implementation.createHTMLDocument(title)`: a detached `<html>` with head, title and body.
    pub(super) fn create_html_document(&mut self, title: &str) -> R {
        let html = self.create_element_node("html");
        let head = self.create_element_node("head");
        let body = self.create_element_node("body");
        let (Some(Host::Element(h)), Some(Host::Element(hd)), Some(Host::Element(b))) =
            (html.host_kind(), head.host_kind(), body.host_kind())
        else {
            return Ok(V::Null);
        };
        self.dom_insert(h, &head, None)?;
        self.dom_insert(h, &body, None)?;
        let t = self.create_element_node("title");
        if let Some(Host::Element(ti)) = t.host_kind() {
            self.element_set(ti, "textContent", V::str(title))?;
        }
        self.dom_insert(hd, &t, None)?;
        let _ = b;
        let d = V::object(vec![("%domdoc", html.clone())]);
        d.set_own("documentElement", html);
        d.set_own("head", head);
        d.set_own("body", body);
        d.set_own("nodeType", V::Num(9.0));
        d.set_own("contentType", V::str("text/html"));
        d.set_own("title", V::str(title));
        Ok(d)
    }

    pub(super) fn parse_from_string(&mut self, args: &[V]) -> R<Option<V>> {
        let html = self.to_str(&arg(args, 0))?;
        let ty = self.to_str(&arg(args, 1))?;
        let frag = self.create_fragment();
        if let Some(fi) = frag.element() {
            if ty.contains("xml") && !xml_well_formed(&html) {
                self.set_inner_html_v(
                    fi,
                    "<parsererror>error on line 1: XML parsing error</parsererror>",
                );
            } else if ty.contains("xml") {
                // an XML parse: names keep their case, namespaces come from `xmlns`
                self.parse_xml_into(fi, &html);
            } else {
                self.set_inner_html_v(fi, &html);
            }
        }
        // an XML document's root is its first element, not a wrapper: `<x-a y="1"/>` is the documentElement
        let root = match frag.element() {
            Some(fi) if ty.contains("xml") => self.child_elements(fi).first().cloned(),
            _ => None,
        };
        let root = root.unwrap_or_else(|| frag.clone());
        let d = V::object(vec![("%domdoc", frag.clone())]);
        d.set_own("body", frag.clone());
        d.set_own("documentElement", root.clone());
        d.set_own("head", self.create_fragment());
        if ty == "text/html" {
            // an HTML document: `html` holding `head` and `body` (the markup goes to the body)
            let html_el = self.create_element_node("html");
            let head = self.create_element_node("head");
            let body = self.create_element_node("body");
            if let (Some(h), Some(b), Some(f)) = (html_el.element(), body.element(), frag.element())
            {
                let _ = self.dom_insert(h, &head, None);
                let _ = self.dom_insert(h, &body, None);
                for k in self.child_nodes(f) {
                    let _ = self.dom_insert(b, &k, None);
                }
            }
            d.set_own("%domdoc", body.clone());
            d.set_own("body", body);
            d.set_own("head", head);
            d.set_own("documentElement", html_el);
        } else if ty == "application/xhtml+xml" {
            if let Some(b) = self
                .child_elements(root.element().unwrap_or(0))
                .into_iter()
                .find(|c| c.element().is_some_and(|i| self.tag(i) == "body"))
            {
                d.set_own("body", b);
            }
        }
        d.set_own("nodeType", V::Num(9.0));
        d.set_own("contentType", V::str(&ty));
        d.set_own("title", V::str(""));
        Ok(Some(d))
    }

    // ───────────── customElements ─────────────

    pub(super) fn custom_elements_static(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        let key = |n: &str| format!("%ce:{n}");
        Ok(Some(match name {
            "define" => {
                let n = self.to_str(&arg(args, 0))?;
                if !n.contains('-') || n.chars().any(|c| c.is_ascii_uppercase()) {
                    return throw(self, "SyntaxError", &format!("Failed to execute 'define' on 'CustomElementRegistry': \"{n}\" is not a valid custom element name")).map(Some);
                }
                if self.get_expando(&Tgt::Window, &key(&n)).is_some() {
                    return throw(self, "NotSupportedError", &format!("Failed to execute 'define' on 'CustomElementRegistry': the name \"{n}\" has already been used with this registry")).map(Some);
                }
                let class = arg(args, 1);
                self.set_expando(Tgt::Window, &key(&n), class.clone());
                let existing = self
                    .with_doc(|d| d.get_elements_by_tag_name(&n))
                    .unwrap_or_default();
                for i in existing {
                    self.ce_upgrade(i, &class)?;
                }
                V::Undef
            }
            "get" => {
                let n = self.to_str(&arg(args, 0))?;
                self.get_expando(&Tgt::Window, &key(&n)).unwrap_or(V::Undef)
            }
            "whenDefined" => {
                let n = self.to_str(&arg(args, 0))?;
                let c = self.get_expando(&Tgt::Window, &key(&n)).unwrap_or(V::Undef);
                self.promise_resolved(c)
            }
            "upgrade" => {
                if let Some(Host::Element(i)) = arg(args, 0).host_kind() {
                    self.ce_upgrade_if_defined(i)?;
                }
                V::Undef
            }
            _ => return Ok(None),
        }))
    }

    /// A method or accessor `key` found on the prototype chain of a custom element's class.
    pub(super) fn ce_member(&mut self, i: usize, this: &V, key: &str) -> R<Option<V>> {
        let Some(class) = self.get_expando(&Tgt::Element(i), "%ce_class") else {
            return Ok(None);
        };
        let proto = self.get_member(&class, "prototype")?;
        let v = self.get_member(&proto, key)?;
        Ok(if v.is_function() {
            Some(V::Obj(Obj::new(Kind::BoundFn(v, this.clone(), vec![]))))
        } else {
            None
        })
    }

    /// The registered class for custom element `i`'s tag, if defined.
    fn ce_class_for(&mut self, i: usize) -> Option<V> {
        let tag = self
            .with_doc(|d| d.elements.get(i).map(|e| e.tag_name.to_ascii_lowercase()))
            .flatten()?;
        if !tag.contains('-') {
            return None;
        }
        self.get_expando(&Tgt::Window, &format!("%ce:{tag}"))
    }

    pub(super) fn ce_upgrade_if_defined(&mut self, i: usize) -> R<()> {
        if self.get_expando(&Tgt::Element(i), "%ce_class").is_some() {
            return Ok(());
        }
        match self.ce_class_for(i) {
            Some(c) => self.ce_upgrade(i, &c),
            None => Ok(()),
        }
    }

    /// Run `class`'s constructor on the existing element, then its attribute and connected reactions.
    pub(super) fn ce_upgrade(&mut self, i: usize, class: &V) -> R<()> {
        if self.get_expando(&Tgt::Element(i), "%ce_class").is_some() {
            return Ok(());
        }
        self.set_expando(Tgt::Element(i), "%ce_class", class.clone());
        let el = V::host(Host::Element(i));
        self.run_ctor(class, &el, vec![])?;
        let attrs: Vec<(String, String)> = self
            .with_doc(|d| {
                d.elements.get(i).map(|e| {
                    e.attrs()
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .collect()
                })
            })
            .flatten()
            .unwrap_or_default();
        for (k, v) in attrs {
            self.ce_attribute_changed(i, &k, None, Some(&v));
        }
        let connected = self
            .with_doc(|d| d.elements.get(i).is_some_and(|e| e.node.connected))
            .unwrap_or(false);
        if connected {
            self.ce_reaction(i, "connectedCallback", vec![]);
        }
        Ok(())
    }

    /// Call a lifecycle method of the element's custom class, reporting (not propagating) what it throws.
    pub(super) fn ce_reaction(&mut self, i: usize, name: &str, args: Vec<V>) {
        let Some(class) = self.get_expando(&Tgt::Element(i), "%ce_class") else {
            return;
        };
        let Ok(proto) = self.get_member(&class, "prototype") else {
            return;
        };
        let Ok(f) = self.get_member(&proto, name) else {
            return;
        };
        if f.is_function() {
            if let Err(Ctl::Throw(e)) = self.call(&f, V::host(Host::Element(i)), args) {
                self.report_uncaught(&e);
            }
        }
    }

    pub(super) fn ce_attribute_changed(
        &mut self,
        i: usize,
        name: &str,
        old: Option<&str>,
        new: Option<&str>,
    ) {
        let Some(class) = self.get_expando(&Tgt::Element(i), "%ce_class") else {
            return;
        };
        let Ok(observed) = self.get_member(&class, "observedAttributes") else {
            return;
        };
        let list = self.iterate(&observed).unwrap_or_default();
        if list.iter().any(|v| matches!(v, V::Str(s) if &**s == name)) {
            let o = |x: Option<&str>| x.map_or(V::Null, V::str);
            self.ce_reaction(
                i,
                "attributeChangedCallback",
                vec![V::str(name), o(old), o(new)],
            );
        }
    }

    /// Connected/disconnected reactions for `root` and the custom elements below it.
    pub(super) fn ce_connection_change(&mut self, root: usize, connected: bool) {
        let mut all = vec![root];
        self.with_doc(|d| d.walk_children(root, &mut |idx, _| all.push(idx)));
        for i in all {
            if connected {
                let _ = self.ce_upgrade_if_defined(i);
            }
            self.ce_reaction(
                i,
                if connected {
                    "connectedCallback"
                } else {
                    "disconnectedCallback"
                },
                vec![],
            );
        }
    }

    // ───────────── TreeWalker / NodeIterator ─────────────

    pub(super) fn create_walker(&mut self, args: &[V], iterator: bool) -> R {
        let root = arg(args, 0);
        let show = match args.get(1) {
            Some(v) if !matches!(v, V::Undef) => self.to_num(v)? as u32,
            _ => 0xFFFF_FFFF,
        };
        let w = V::object(vec![("%tw", V::Bool(true))]);
        w.set_own("root", root.clone());
        w.set_own("whatToShow", V::Num(f64::from(show)));
        w.set_own("filter", args.get(2).cloned().unwrap_or(V::Null));
        w.set_own(
            if iterator {
                "referenceNode"
            } else {
                "currentNode"
            },
            root,
        );
        Ok(w)
    }

    fn walker_accept(&mut self, w: &V, n: &V) -> R<u32> {
        let show = match w.own("whatToShow") {
            Some(V::Num(x)) => x as u32,
            _ => 0xFFFF_FFFF,
        };
        let t = node_type(n);
        if t == 0 || show & (1u32 << (t - 1)) == 0 {
            return Ok(3);
        }
        let f = w.own("filter").unwrap_or(V::Null);
        let r = if f.is_function() {
            self.call(&f, V::Undef, vec![n.clone()])?
        } else if matches!(f, V::Obj(_)) {
            let m = self.get_member(&f, "acceptNode")?;
            if m.is_function() {
                self.call(&m, f.clone(), vec![n.clone()])?
            } else {
                V::Num(1.0)
            }
        } else {
            V::Num(1.0)
        };
        Ok(self.to_num(&r)? as u32)
    }

    /// The node after `from` in document order below `root`; `skip` jumps over `from`'s subtree.
    fn pre_next(&self, from: &V, root: &V, skip: bool) -> Option<V> {
        if !skip {
            if let Some(k) = kids(self, from).into_iter().next() {
                return Some(k);
            }
        }
        let mut cur = from.clone();
        loop {
            if same(&cur, root) {
                return None;
            }
            let p = parent(self, &cur)?;
            let sibs = kids(self, &p);
            let pos = sibs.iter().position(|s| same(s, &cur))?;
            if let Some(n) = sibs.get(pos + 1) {
                return Some(n.clone());
            }
            cur = p;
        }
    }

    fn pre_prev(&self, from: &V, root: &V) -> Option<V> {
        if same(from, root) {
            return None;
        }
        let p = parent(self, from)?;
        let sibs = kids(self, &p);
        let pos = sibs.iter().position(|s| same(s, from))?;
        if pos == 0 {
            return Some(p);
        }
        let mut cur = sibs[pos - 1].clone();
        loop {
            match kids(self, &cur).pop() {
                Some(l) => cur = l,
                None => return Some(cur),
            }
        }
    }

    pub(super) fn walker_method(&mut self, w: &V, name: &str) -> R<V> {
        let root = w.own("root").unwrap_or(V::Null);
        let cur_key = if w.own("referenceNode").is_some() {
            "referenceNode"
        } else {
            "currentNode"
        };
        let cur = w.own(cur_key).unwrap_or(V::Null);
        let moved = |me: &mut Self, n: Option<V>| -> V {
            match n {
                Some(n) => {
                    w.set_own(cur_key, n.clone());
                    let _ = me;
                    n
                }
                None => V::Null,
            }
        };
        match name {
            "nextNode" => {
                let mut at = cur;
                let mut skip = false;
                loop {
                    let Some(n) = self.pre_next(&at, &root, skip) else {
                        return Ok(V::Null);
                    };
                    match self.walker_accept(w, &n)? {
                        1 => return Ok(moved(self, Some(n))),
                        2 if cur_key == "currentNode" => {
                            skip = true;
                            at = n;
                        }
                        _ => {
                            skip = false;
                            at = n;
                        }
                    }
                }
            }
            "previousNode" => {
                let mut at = cur;
                loop {
                    let Some(n) = self.pre_prev(&at, &root) else {
                        return Ok(V::Null);
                    };
                    if self.walker_accept(w, &n)? == 1 && !same(&n, &root)
                        || (self.walker_accept(w, &n)? == 1 && cur_key == "referenceNode")
                    {
                        return Ok(moved(self, Some(n)));
                    }
                    at = n;
                }
            }
            "parentNode" => {
                let mut at = cur;
                while !same(&at, &root) {
                    let Some(p) = parent(self, &at) else { break };
                    if self.walker_accept(w, &p)? == 1 {
                        return Ok(moved(self, Some(p)));
                    }
                    at = p;
                }
                Ok(V::Null)
            }
            "firstChild" | "lastChild" => {
                let mut list = kids(self, &cur);
                if name == "lastChild" {
                    list.reverse();
                }
                for k in list {
                    if self.walker_accept(w, &k)? == 1 {
                        return Ok(moved(self, Some(k)));
                    }
                }
                Ok(V::Null)
            }
            "nextSibling" | "previousSibling" => {
                let Some(p) = parent(self, &cur) else {
                    return Ok(V::Null);
                };
                let sibs = kids(self, &p);
                let Some(pos) = sibs.iter().position(|s| same(s, &cur)) else {
                    return Ok(V::Null);
                };
                let cand: Vec<V> = if name == "nextSibling" {
                    sibs[pos + 1..].to_vec()
                } else {
                    sibs[..pos].iter().rev().cloned().collect()
                };
                for k in cand {
                    if self.walker_accept(w, &k)? == 1 {
                        return Ok(moved(self, Some(k)));
                    }
                }
                Ok(V::Null)
            }
            "detach" => Ok(V::Undef),
            _ => Ok(V::Undef),
        }
    }

    // ───────────── Range ─────────────

    pub(super) fn create_range(&mut self) -> V {
        let r = V::object(vec![("%range", V::Bool(true))]);
        let doc = V::host(Host::Document);
        for k in ["startContainer", "endContainer", "commonAncestorContainer"] {
            r.set_own(k, doc.clone());
        }
        r.set_own("startOffset", V::Num(0.0));
        r.set_own("endOffset", V::Num(0.0));
        r.set_own("collapsed", V::Bool(true));
        r
    }

    fn range_refresh(&mut self, r: &V) {
        let s = r.own("startContainer").unwrap_or(V::Null);
        let e = r.own("endContainer").unwrap_or(V::Null);
        let so = r.own("startOffset").unwrap_or(V::Num(0.0));
        let eo = r.own("endOffset").unwrap_or(V::Num(0.0));
        r.set_own(
            "collapsed",
            V::Bool(same(&s, &e) && matches!((&so, &eo), (V::Num(a), V::Num(b)) if a == b)),
        );
        // common ancestor: the deepest ancestor of start that also contains end
        let mut anc = Some(s.clone());
        let mut chain = Vec::new();
        while let Some(a) = anc {
            chain.push(a.clone());
            anc = parent(self, &a);
        }
        let mut cur = Some(e);
        let mut common = s;
        while let Some(c) = cur {
            if chain.iter().any(|x| same(x, &c)) {
                common = c;
                break;
            }
            cur = parent(self, &c);
        }
        r.set_own("commonAncestorContainer", common);
    }

    fn node_index(&self, n: &V) -> f64 {
        parent(self, n)
            .and_then(|p| kids(self, &p).iter().position(|s| same(s, n)))
            .unwrap_or(0) as f64
    }

    fn node_len(&self, n: &V) -> f64 {
        match n.host_kind() {
            Some(Host::TextNode(t)) => self
                .with_doc(|d| d.nodes.get(t).map_or(0, |x| x.node_value.chars().count()))
                .unwrap_or(0) as f64,
            _ => kids(self, n).len() as f64,
        }
    }

    pub(super) fn range_method(&mut self, r: &V, name: &str, args: &[V]) -> R<V> {
        let a0 = arg(args, 0);
        let off = |me: &mut Self, i: usize| -> R<V> { Ok(V::Num(me.to_num(&arg(args, i))?)) };
        match name {
            "setStart" | "setEnd" => {
                let o = off(self, 1)?;
                let (c, ok) = if name == "setStart" {
                    ("startContainer", "startOffset")
                } else {
                    ("endContainer", "endOffset")
                };
                r.set_own(c, a0);
                r.set_own(ok, o);
                if name == "setStart" && r.own("%end_set").is_none() {
                    r.set_own("endContainer", r.own("startContainer").unwrap_or(V::Null));
                    r.set_own("endOffset", r.own("startOffset").unwrap_or(V::Num(0.0)));
                }
                if name == "setEnd" {
                    r.set_own("%end_set", V::Bool(true));
                }
            }
            "setStartBefore" | "setStartAfter" | "setEndBefore" | "setEndAfter" | "selectNode" => {
                let p = parent(self, &a0).unwrap_or(V::host(Host::Document));
                let idx = self.node_index(&a0);
                let (before, start, end) = match name {
                    "setStartBefore" => (true, true, false),
                    "setStartAfter" => (false, true, false),
                    "setEndBefore" => (true, false, true),
                    "setEndAfter" => (false, false, true),
                    _ => (true, true, true),
                };
                if start {
                    r.set_own("startContainer", p.clone());
                    r.set_own("startOffset", V::Num(if before { idx } else { idx + 1.0 }));
                }
                if end {
                    r.set_own("endContainer", p);
                    r.set_own(
                        "endOffset",
                        V::Num(if name == "selectNode" || !before {
                            idx + 1.0
                        } else {
                            idx
                        }),
                    );
                    r.set_own("%end_set", V::Bool(true));
                }
            }
            "selectNodeContents" => {
                r.set_own("startContainer", a0.clone());
                r.set_own("startOffset", V::Num(0.0));
                r.set_own("endContainer", a0.clone());
                r.set_own("endOffset", V::Num(self.node_len(&a0)));
                r.set_own("%end_set", V::Bool(true));
            }
            "collapse" => {
                let to_start = args.first().is_some_and(V::truthy);
                let (c, o) = if to_start {
                    ("startContainer", "startOffset")
                } else {
                    ("endContainer", "endOffset")
                };
                r.set_own("startContainer", r.own(c).unwrap_or(V::Null));
                r.set_own("endContainer", r.own(c).unwrap_or(V::Null));
                r.set_own("startOffset", r.own(o).unwrap_or(V::Num(0.0)));
                r.set_own("endOffset", r.own(o).unwrap_or(V::Num(0.0)));
            }
            "cloneRange" => {
                let n = self.create_range();
                for k in [
                    "startContainer",
                    "endContainer",
                    "startOffset",
                    "endOffset",
                    "collapsed",
                    "commonAncestorContainer",
                    "%end_set",
                ] {
                    if let Some(v) = r.own(k) {
                        n.set_own(k, v);
                    }
                }
                return Ok(n);
            }
            "toString" => {
                let (s, e) = (
                    r.own("startContainer").unwrap_or(V::Null),
                    r.own("endContainer").unwrap_or(V::Null),
                );
                let num = |k: &str| {
                    if let Some(V::Num(n)) = r.own(k) {
                        n as usize
                    } else {
                        0
                    }
                };
                let text = match (s.host_kind(), same(&s, &e)) {
                    (Some(Host::TextNode(t)), true) => {
                        let v = self
                            .with_doc(|d| d.nodes.get(t).map(|x| x.node_value.clone()))
                            .flatten()
                            .unwrap_or_default();
                        v.chars()
                            .skip(num("startOffset"))
                            .take(num("endOffset").saturating_sub(num("startOffset")))
                            .collect()
                    }
                    (Some(Host::Element(i)), true) => {
                        let ks = self.child_nodes(i);
                        let mut out = String::new();
                        for k in ks
                            .iter()
                            .skip(num("startOffset"))
                            .take(num("endOffset").saturating_sub(num("startOffset")))
                        {
                            out.push_str(&self.node_text(k));
                        }
                        out
                    }
                    _ => self.node_text(&s),
                };
                return Ok(V::str(&text));
            }
            "getBoundingClientRect" => {
                return Ok(V::object(vec![
                    ("x", V::Num(0.0)),
                    ("y", V::Num(0.0)),
                    ("width", V::Num(0.0)),
                    ("height", V::Num(0.0)),
                    ("top", V::Num(0.0)),
                    ("left", V::Num(0.0)),
                    ("right", V::Num(0.0)),
                    ("bottom", V::Num(0.0)),
                ]));
            }
            "getClientRects" => return Ok(V::array(vec![])),
            "cloneContents" | "extractContents" | "deleteContents" => {
                let b = self.range_bounds(r);
                let frag = self.range_collect(b.clone(), name == "cloneContents")?;
                if name != "cloneContents" {
                    self.range_collapse_after(r, b);
                }
                self.range_refresh(r);
                return Ok(if name == "deleteContents" {
                    V::Undef
                } else {
                    frag
                });
            }
            "insertNode" => {
                self.range_insert(r, &a0)?;
            }
            "surroundContents" => {
                let b = self.range_bounds(r);
                let frag = self.range_collect(b.clone(), false)?;
                self.range_collapse_after(r, b);
                if let Some(Host::Element(np)) = a0.host_kind() {
                    for c in kids(self, &a0) {
                        self.dom_remove_self(&c);
                    }
                    let _ = np;
                    self.range_insert(r, &a0)?;
                    if let Some(Host::Element(np)) = a0.host_kind() {
                        self.dom_insert(np, &frag, None)?;
                    }
                }
                return self.range_method(r, "selectNode", &[a0]);
            }
            "createContextualFragment" => {
                let html = self.to_str(&a0)?;
                let div = self.create_element_node("div");
                let frag = self.create_fragment();
                if let (Some(Host::Element(d)), Some(Host::Element(f))) =
                    (div.host_kind(), frag.host_kind())
                {
                    self.set_inner_html_v(d, &html);
                    for c in kids(self, &div) {
                        self.dom_insert(f, &c, None)?;
                    }
                }
                return Ok(frag);
            }
            "detach" => {}
            _ => return Ok(V::Undef),
        }
        self.range_refresh(r);
        Ok(V::Undef)
    }

    fn range_bounds(&self, r: &V) -> (V, usize, V, usize) {
        let num = |k: &str| {
            if let Some(V::Num(n)) = r.own(k) {
                n as usize
            } else {
                0
            }
        };
        (
            r.own("startContainer").unwrap_or(V::Null),
            num("startOffset"),
            r.own("endContainer").unwrap_or(V::Null),
            num("endOffset"),
        )
    }

    fn is_incl_ancestor(&self, a: &V, b: &V) -> bool {
        let mut cur = Some(b.clone());
        while let Some(c) = cur {
            if same(a, &c) {
                return true;
            }
            cur = parent(self, &c);
        }
        false
    }

    fn text_data(&self, n: &V) -> Option<String> {
        match n.host_kind() {
            Some(Host::TextNode(t)) => Some(
                self.with_doc(|d| d.nodes.get(t).map(|x| x.node_value.clone()))
                    .flatten()
                    .unwrap_or_default(),
            ),
            _ => None,
        }
    }

    fn put_text(&mut self, n: &V, s: String) {
        if let Some(Host::TextNode(t)) = n.host_kind() {
            self.set_text_data(t, s);
        }
    }

    /// DOM "clone/extract the contents" of the range `(sc,so)..(ec,eo)` into a new fragment.
    fn range_collect(&mut self, b: (V, usize, V, usize), clone_only: bool) -> R<V> {
        let (sc, so, ec, eo) = b;
        let frag = self.create_fragment();
        let Some(Host::Element(fi)) = frag.host_kind() else {
            return Ok(frag);
        };
        if same(&sc, &ec) && so == eo {
            return Ok(frag);
        }
        let sub = |s: &str, from: usize, to: usize| -> String {
            s.chars().skip(from).take(to.saturating_sub(from)).collect()
        };
        if same(&sc, &ec) {
            if let Some(data) = self.text_data(&sc) {
                let piece = self.create_text_node_v(&sub(&data, so, eo));
                self.dom_insert(fi, &piece, None)?;
                if !clone_only {
                    let new: String = data.chars().take(so).chain(data.chars().skip(eo)).collect();
                    self.put_text(&sc, new);
                }
                return Ok(frag);
            }
        }
        let mut common = sc.clone();
        while !self.is_incl_ancestor(&common, &ec) {
            let Some(p) = parent(self, &common) else {
                break;
            };
            common = p;
        }
        let ckids = kids(self, &common);
        let idx = |n: &V| ckids.iter().position(|k| same(k, n));
        let child_under = |me: &Self, n: &V| -> Option<V> {
            let mut cur = n.clone();
            loop {
                let p = parent(me, &cur)?;
                if same(&p, &common) {
                    return Some(cur);
                }
                cur = p;
            }
        };
        let first_partial = if self.is_incl_ancestor(&sc, &ec) {
            None
        } else {
            child_under(self, &sc)
        };
        let last_partial = if self.is_incl_ancestor(&ec, &sc) {
            None
        } else {
            child_under(self, &ec)
        };
        let start = first_partial
            .as_ref()
            .and_then(|f| idx(f))
            .map_or(so, |i| i + 1);
        let end = last_partial.as_ref().and_then(|l| idx(l)).unwrap_or(eo);
        let contained: Vec<V> = ckids
            .iter()
            .skip(start)
            .take(end.saturating_sub(start))
            .cloned()
            .collect();
        if let Some(fp) = &first_partial {
            if let Some(data) = self.text_data(&sc) {
                let len = data.chars().count();
                let piece = self.create_text_node_v(&sub(&data, so, len));
                self.dom_insert(fi, &piece, None)?;
                if !clone_only {
                    self.put_text(&sc, data.chars().take(so).collect());
                }
            } else {
                let c = self.dom_clone(fp, false);
                self.dom_insert_v(&frag, &c)?;
                let inner = self.range_collect(
                    (sc.clone(), so, fp.clone(), self.node_len(fp) as usize),
                    clone_only,
                )?;
                self.dom_insert_v(&c, &inner)?;
            }
        }
        for c in contained {
            let n = if clone_only {
                self.dom_clone(&c, true)
            } else {
                c
            };
            self.dom_insert_v(&frag, &n)?;
        }
        if let Some(lp) = &last_partial {
            if let Some(data) = self.text_data(&ec) {
                let piece = self.create_text_node_v(&sub(&data, 0, eo));
                self.dom_insert(fi, &piece, None)?;
                if !clone_only {
                    self.put_text(&ec, data.chars().skip(eo).collect());
                }
            } else {
                let c = self.dom_clone(lp, false);
                self.dom_insert_v(&frag, &c)?;
                let inner = self.range_collect((lp.clone(), 0, ec.clone(), eo), clone_only)?;
                self.dom_insert_v(&c, &inner)?;
            }
        }
        Ok(frag)
    }

    fn dom_insert_v(&mut self, parent: &V, node: &V) -> R<()> {
        if let Some(Host::Element(p)) = parent.host_kind() {
            self.dom_insert(p, node, None)?;
        }
        Ok(())
    }

    /// After extraction, collapse the range per the spec's "new node/offset" rule.
    fn range_collapse_after(&mut self, r: &V, b: (V, usize, V, usize)) {
        let (sc, so, ec, _) = b;
        let (node, off) = if self.is_incl_ancestor(&sc, &ec) {
            (sc, so)
        } else {
            let mut reference = sc.clone();
            while let Some(p) = parent(self, &reference) {
                if self.is_incl_ancestor(&p, &ec) {
                    break;
                }
                reference = p;
            }
            match parent(self, &reference) {
                Some(p) => {
                    let i = self.node_index(&reference) as usize + 1;
                    (p, i)
                }
                None => (sc, so),
            }
        };
        r.set_own("startContainer", node.clone());
        r.set_own("endContainer", node);
        r.set_own("startOffset", V::Num(off as f64));
        r.set_own("endOffset", V::Num(off as f64));
    }

    fn range_insert(&mut self, r: &V, node: &V) -> R<()> {
        let (sc, so, _, _) = self.range_bounds(r);
        let was_collapsed = matches!(r.own("collapsed"), Some(V::Bool(true)));
        let (par, before) = if let Some(data) = self.text_data(&sc) {
            let len = data.chars().count();
            let Some(p) = parent(self, &sc) else {
                return Ok(());
            };
            let tail = if so < len {
                let t: String = data.chars().skip(so).collect();
                self.put_text(&sc, data.chars().take(so).collect());
                let nt = self.create_text_node_v(&t);
                let after = kids(self, &p)
                    .into_iter()
                    .skip_while(|k| !same(k, &sc))
                    .nth(1);
                if let Some(Host::Element(pi)) = p.host_kind() {
                    self.dom_insert(pi, &nt, after.as_ref())?;
                }
                Some(nt)
            } else {
                kids(self, &p)
                    .into_iter()
                    .skip_while(|k| !same(k, &sc))
                    .nth(1)
            };
            (p, tail)
        } else {
            let ks = kids(self, &sc);
            (sc.clone(), ks.get(so).cloned())
        };
        if let Some(Host::Element(pi)) = par.host_kind() {
            self.dom_insert(pi, node, before.as_ref())?;
            if was_collapsed {
                let i = self.node_index(node) + 1.0;
                r.set_own("endContainer", par);
                r.set_own("endOffset", V::Num(i));
            }
        }
        Ok(())
    }

    fn node_text(&self, n: &V) -> String {
        match n.host_kind() {
            Some(Host::Element(i)) => self
                .with_doc(|d| super::host::text_content(d, i))
                .unwrap_or_default(),
            Some(Host::TextNode(t)) => self
                .with_doc(|d| d.nodes.get(t).map(|x| x.node_value.clone()))
                .flatten()
                .unwrap_or_default(),
            _ => String::new(),
        }
    }
}

/// A tag-balance check, enough to tell a malformed XML document from a well-formed one.
fn xml_well_formed(src: &str) -> bool {
    let mut stack: Vec<String> = Vec::new();
    let mut rest = src;
    let mut roots = 0;
    while let Some(p) = rest.find('<') {
        rest = &rest[p..];
        if let Some(r) = rest.strip_prefix("<!--") {
            match r.find("-->") {
                Some(e) => rest = &r[e + 3..],
                None => return false,
            }
            continue;
        }
        if let Some(r) = rest.strip_prefix("<![CDATA[") {
            match r.find("]]>") {
                Some(e) => rest = &r[e + 3..],
                None => return false,
            }
            continue;
        }
        let Some(end) = rest.find('>') else {
            return false;
        };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            if stack.pop().as_deref() != Some(name.trim()) {
                return false;
            }
        } else {
            let selfclose = tag.ends_with('/');
            let name = tag
                .trim_end_matches('/')
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_string();
            if name.is_empty() {
                return false;
            }
            if stack.is_empty() {
                roots += 1;
            }
            if !selfclose {
                stack.push(name);
            }
        }
    }
    stack.is_empty() && roots <= 1
}
