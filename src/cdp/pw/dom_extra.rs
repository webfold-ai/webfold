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
        Some(Host::TextNode(t)) => it.with_doc(|d| d.nodes.get(t).and_then(|x| x.parent)).flatten().map(|p| it.elem(p)),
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
        if open { self.get_expando(&Tgt::Element(i), "%shadow") } else { None }
    }

    /// DOM methods of this module on `element`.
    pub(super) fn dom_extra_element_method(&mut self, i: usize, name: &str, args: &[V]) -> R<Option<V>> {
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

    pub(super) fn parse_from_string(&mut self, args: &[V]) -> R<Option<V>> {
        let html = self.to_str(&arg(args, 0))?;
        let ty = self.to_str(&arg(args, 1))?;
        let frag = self.create_fragment();
        if let Some(fi) = frag.element() {
            self.set_inner_html_v(fi, &html);
        }
        let d = V::object(vec![("%domdoc", frag.clone())]);
        d.set_own("body", frag.clone());
        d.set_own("documentElement", frag);
        d.set_own("head", self.create_fragment());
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
                self.set_expando(Tgt::Window, &key(&n), arg(args, 1));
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
            "upgrade" => V::Undef,
            _ => return Ok(None),
        }))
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
        w.set_own(if iterator { "referenceNode" } else { "currentNode" }, root);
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
            if m.is_function() { self.call(&m, f.clone(), vec![n.clone()])? } else { V::Num(1.0) }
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
        let cur_key = if w.own("referenceNode").is_some() { "referenceNode" } else { "currentNode" };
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
                    let Some(n) = self.pre_next(&at, &root, skip) else { return Ok(V::Null) };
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
                    let Some(n) = self.pre_prev(&at, &root) else { return Ok(V::Null) };
                    if self.walker_accept(w, &n)? == 1 && !same(&n, &root) || (self.walker_accept(w, &n)? == 1 && cur_key == "referenceNode") {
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
                let Some(p) = parent(self, &cur) else { return Ok(V::Null) };
                let sibs = kids(self, &p);
                let Some(pos) = sibs.iter().position(|s| same(s, &cur)) else { return Ok(V::Null) };
                let cand: Vec<V> = if name == "nextSibling" { sibs[pos + 1..].to_vec() } else { sibs[..pos].iter().rev().cloned().collect() };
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
        r.set_own("collapsed", V::Bool(same(&s, &e) && matches!((&so, &eo), (V::Num(a), V::Num(b)) if a == b)));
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
        parent(self, n).and_then(|p| kids(self, &p).iter().position(|s| same(s, n))).unwrap_or(0) as f64
    }

    fn node_len(&self, n: &V) -> f64 {
        match n.host_kind() {
            Some(Host::TextNode(t)) => self.with_doc(|d| d.nodes.get(t).map_or(0, |x| x.node_value.chars().count())).unwrap_or(0) as f64,
            _ => kids(self, n).len() as f64,
        }
    }

    pub(super) fn range_method(&mut self, r: &V, name: &str, args: &[V]) -> R<V> {
        let a0 = arg(args, 0);
        let off = |me: &mut Self, i: usize| -> R<V> { Ok(V::Num(me.to_num(&arg(args, i))?)) };
        match name {
            "setStart" | "setEnd" => {
                let o = off(self, 1)?;
                let (c, ok) = if name == "setStart" { ("startContainer", "startOffset") } else { ("endContainer", "endOffset") };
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
                    r.set_own("endOffset", V::Num(if name == "selectNode" || !before { idx + 1.0 } else { idx }));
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
                let (c, o) = if to_start { ("startContainer", "startOffset") } else { ("endContainer", "endOffset") };
                r.set_own("startContainer", r.own(c).unwrap_or(V::Null));
                r.set_own("endContainer", r.own(c).unwrap_or(V::Null));
                r.set_own("startOffset", r.own(o).unwrap_or(V::Num(0.0)));
                r.set_own("endOffset", r.own(o).unwrap_or(V::Num(0.0)));
            }
            "cloneRange" => {
                let n = self.create_range();
                for k in ["startContainer", "endContainer", "startOffset", "endOffset", "collapsed", "commonAncestorContainer", "%end_set"] {
                    if let Some(v) = r.own(k) {
                        n.set_own(k, v);
                    }
                }
                return Ok(n);
            }
            "toString" => {
                let (s, e) = (r.own("startContainer").unwrap_or(V::Null), r.own("endContainer").unwrap_or(V::Null));
                let num = |k: &str| if let Some(V::Num(n)) = r.own(k) { n as usize } else { 0 };
                let text = match (s.host_kind(), same(&s, &e)) {
                    (Some(Host::TextNode(t)), true) => {
                        let v = self.with_doc(|d| d.nodes.get(t).map(|x| x.node_value.clone())).flatten().unwrap_or_default();
                        v.chars().skip(num("startOffset")).take(num("endOffset").saturating_sub(num("startOffset"))).collect()
                    }
                    (Some(Host::Element(i)), true) => {
                        let ks = self.child_nodes(i);
                        let mut out = String::new();
                        for k in ks.iter().skip(num("startOffset")).take(num("endOffset").saturating_sub(num("startOffset"))) {
                            out.push_str(&self.node_text(k));
                        }
                        out
                    }
                    _ => self.node_text(&s),
                };
                return Ok(V::str(&text));
            }
            "getBoundingClientRect" => {
                return Ok(V::object(vec![("x", V::Num(0.0)), ("y", V::Num(0.0)), ("width", V::Num(0.0)), ("height", V::Num(0.0)), ("top", V::Num(0.0)), ("left", V::Num(0.0)), ("right", V::Num(0.0)), ("bottom", V::Num(0.0))]));
            }
            "getClientRects" => return Ok(V::array(vec![])),
            "detach" | "deleteContents" | "insertNode" | "surroundContents" => {}
            _ => return Ok(V::Undef),
        }
        self.range_refresh(r);
        Ok(V::Undef)
    }

    fn node_text(&self, n: &V) -> String {
        match n.host_kind() {
            Some(Host::Element(i)) => self.with_doc(|d| super::host::text_content(d, i)).unwrap_or_default(),
            Some(Host::TextNode(t)) => self.with_doc(|d| d.nodes.get(t).map(|x| x.node_value.clone())).flatten().unwrap_or_default(),
            _ => String::new(),
        }
    }
}
