//! Namespace-aware DOM: which names are case-folded (only HTML elements' and their attributes), `createElementNS`,
//! the `*NS` attribute and lookup methods, an attribute's prefix and namespace, and the XML parse behind
//! `DOMParser` (`image/svg+xml`, `text/xml`, `application/xml`, `application/xhtml+xml`), whose names keep their case.

use super::eval::*;
use super::host::arg;
use super::value::*;
use crate::dom::{self, Document};

/// The namespace an attribute name stands for: the well-known prefixes (`xlink:href`, `xml:lang`, `xmlns:x`) and
/// `xmlns` itself; every other attribute is in no namespace. Returns `(prefix, local name, namespace)`.
pub(super) fn attr_parts(name: &str) -> (Option<&str>, &str, Option<&'static str>) {
    if name == "xmlns" {
        return (None, "xmlns", Some(dom::XMLNS_NS));
    }
    match name.split_once(':') {
        Some(("xlink", l)) => (Some("xlink"), l, Some(dom::XLINK_NS)),
        Some(("xml", l)) => (Some("xml"), l, Some(dom::XML_NS)),
        Some(("xmlns", l)) => (Some("xmlns"), l, Some(dom::XMLNS_NS)),
        Some((p, l)) => (Some(p), l, None),
        None => (None, name, None),
    }
}

impl Interp<'_> {
    /// The key an attribute name is looked up under: lower-cased on an HTML element, as written on any other.
    pub(super) fn attr_key(&self, i: usize, name: &str) -> String {
        let html = self
            .with_doc(|d| d.elements.get(i).is_none_or(|e| e.is_html()))
            .unwrap_or(true);
        if html {
            name.to_ascii_lowercase()
        } else {
            name.to_string()
        }
    }

    /// `el.tagName` / `nodeName`: the qualified name, upper-cased on an HTML element only.
    pub(super) fn qualified_name(&self, i: usize) -> String {
        self.with_doc(|d| {
            d.elements.get(i).map(|e| {
                if e.is_html() {
                    e.tag_name.to_ascii_uppercase()
                } else {
                    e.tag_name.clone()
                }
            })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// `document.createElementNS(namespace, qualifiedName)`: the name keeps its case, the element its namespace.
    pub(super) fn create_element_ns(&mut self, ns: &V, qname: &str) -> V {
        // no namespace is the empty string (`namespaceURI` reads it back as null)
        let ns = if ns.is_nullish() {
            String::new()
        } else {
            self.to_str(ns).unwrap_or_default()
        };
        let qname = qname.to_string();
        let i = self
            .mutate(|d| {
                let i = d.create_element(&qname);
                d.elements[i].node.connected = false;
                d.elements[i].namespace_uri = Some(ns);
                i
            })
            .unwrap_or(0);
        V::host(Host::Element(i))
    }

    /// The `*NS` methods of an element and `getElementsByTagNameNS`.
    pub(super) fn element_ns_method(&mut self, i: usize, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        let ns = |me: &mut Self, v: &V| -> R<Option<String>> {
            Ok(if v.is_nullish() {
                None
            } else {
                Some(me.to_str(v)?).filter(|s| !s.is_empty())
            })
        };
        Ok(Some(match name {
            "getAttributeNS" | "hasAttributeNS" => {
                let n = ns(self, &a0)?;
                let local = self.to_str(&arg(args, 1))?;
                let found = self.attr_by_ns(i, n.as_deref(), &local);
                if name == "hasAttributeNS" {
                    V::Bool(found.is_some())
                } else {
                    found.map_or(V::Null, |(_, v)| V::str(&v))
                }
            }
            "setAttributeNS" => {
                let n = ns(self, &a0)?;
                let qname = self.to_str(&arg(args, 1))?;
                let v = self.to_str(&arg(args, 2))?;
                let (_, local, _) = attr_parts(&qname);
                let key = match self.attr_by_ns(i, n.as_deref(), local) {
                    Some((k, _)) => k,
                    None => qname.clone(),
                };
                self.set_attr(i, &key, Some(v));
                V::Undef
            }
            "removeAttributeNS" => {
                let n = ns(self, &a0)?;
                let local = self.to_str(&arg(args, 1))?;
                if let Some((k, _)) = self.attr_by_ns(i, n.as_deref(), &local) {
                    self.set_attr(i, &k, None);
                }
                V::Undef
            }
            "getElementsByTagNameNS" => {
                let n = self.to_str(&a0)?;
                let local = self.to_str(&arg(args, 1))?;
                let found = self.elements_by_ns(Some(i), &n, &local);
                V::array(found.into_iter().map(|e| self.elem(e)).collect())
            }
            _ => return Ok(None),
        }))
    }

    /// The attribute of element `i` in namespace `ns` (`None`: no namespace) with local name `local`: its key and value.
    fn attr_by_ns(&self, i: usize, ns: Option<&str>, local: &str) -> Option<(String, String)> {
        self.with_doc(|d| {
            d.elements.get(i).and_then(|e| {
                e.attrs()
                    .find(|(k, _)| {
                        let (_, l, n) = attr_parts(k);
                        l == local && n == ns
                    })
                    .map(|(k, v)| (k.clone(), v.clone()))
            })
        })
        .flatten()
    }

    /// `getElementsByTagName` under `root` (the document when `None`): an HTML element matches the lower-cased name,
    /// any other by its exact qualified name; `*` matches everything.
    pub(super) fn elements_by_tag(&mut self, root: Option<usize>, name: &str) -> Vec<usize> {
        let lower = name.to_ascii_lowercase();
        self.with_doc(|d| {
            let mut out = Vec::new();
            let mut visit = |idx: usize, e: &dom::Element| {
                if name == "*"
                    || if e.is_html() {
                        e.tag_name.eq_ignore_ascii_case(&lower)
                    } else {
                        e.tag_name == name
                    }
                {
                    out.push(idx);
                }
            };
            match root {
                Some(r) => d.walk_children(r, &mut visit),
                None => {
                    if let Some(r) = d.document_element {
                        if let Some(e) = d.elements.get(r) {
                            visit(r, e);
                        }
                        d.walk_children(r, &mut visit);
                    }
                }
            }
            out
        })
        .unwrap_or_default()
    }

    /// `getElementsByTagNameNS` under `root` (the whole document when `None`); `*` matches any namespace or name.
    pub(super) fn elements_by_ns(
        &mut self,
        root: Option<usize>,
        ns: &str,
        local: &str,
    ) -> Vec<usize> {
        self.with_doc(|d| {
            let mut out = Vec::new();
            let mut visit = |idx: usize, e: &dom::Element| {
                let en =
                    e.namespace_uri
                        .as_deref()
                        .unwrap_or(if e.xml { "" } else { dom::HTML_NS });
                if (ns == "*" || en == ns) && (local == "*" || e.local_name() == local) {
                    out.push(idx);
                }
            };
            match root {
                Some(r) => d.walk_children(r, &mut visit),
                None => {
                    if let Some(r) = d.document_element {
                        if let Some(e) = d.elements.get(r) {
                            visit(r, e);
                        }
                        d.walk_children(r, &mut visit);
                    }
                }
            }
            out
        })
        .unwrap_or_default()
    }

    /// `{name, localName, prefix, namespaceURI, value}` for the `attributes` collection.
    pub(super) fn attr_object(&self, i: usize, k: &str, v: &str) -> V {
        let (prefix, local, ns) = attr_parts(k);
        let _ = i;
        V::object(vec![
            ("name", V::str(k)),
            ("localName", V::str(local)),
            ("prefix", prefix.map_or(V::Null, V::str)),
            ("namespaceURI", ns.map_or(V::Null, V::str)),
            ("value", V::str(v)),
        ])
    }

    /// Parse `xml` into the fragment element `frag` (the content of a `DOMParser` XML document): names keep their case,
    /// each element's namespace comes from the `xmlns` declarations in scope.
    pub(super) fn parse_xml_into(&mut self, frag: usize, xml: &str) {
        self.mutate(|d| build_xml(d, frag, xml));
    }
}

fn build_xml(d: &mut Document, frag: usize, src: &str) {
    // in-scope namespace declarations, innermost last: (prefix, uri); the default namespace has an empty prefix
    let mut scopes: Vec<Vec<(String, String)>> = vec![vec![]];
    let mut stack: Vec<usize> = vec![frag];
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'<' {
            let end = src[i..].find('<').map_or(b.len(), |p| i + p);
            let text = crate::dom::decode_html_entities(&src[i..end]);
            if !text.is_empty() {
                let t = d.create_text_node(&text);
                d.nodes[t].connected = false;
                d.append_text_child(*stack.last().unwrap_or(&frag), t);
            }
            i = end;
            continue;
        }
        let rest = &src[i..];
        if rest.starts_with("<!--") {
            i += rest.find("-->").map_or(rest.len(), |p| p + 3);
        } else if rest.starts_with("<![CDATA[") {
            let end = rest.find("]]>").unwrap_or(rest.len());
            let text = &rest[9..end.max(9)];
            if !text.is_empty() {
                let t = d.create_text_node(text);
                d.nodes[t].connected = false;
                d.append_text_child(*stack.last().unwrap_or(&frag), t);
            }
            i += (end + 3).min(rest.len());
        } else if rest.starts_with("<?") || rest.starts_with("<!") {
            i += rest.find('>').map_or(rest.len(), |p| p + 1);
        } else if rest.starts_with("</") {
            if stack.len() > 1 {
                stack.pop();
                scopes.pop();
            }
            i += rest.find('>').map_or(rest.len(), |p| p + 1);
        } else {
            let end = tag_end(rest);
            let inner = &rest[1..end];
            let self_close = inner.ends_with('/');
            let inner = inner.trim_end_matches('/');
            let name_end = inner
                .find(|c: char| c.is_ascii_whitespace())
                .unwrap_or(inner.len());
            let (name, attr_src) = (&inner[..name_end], &inner[name_end..]);
            let attrs = xml_attrs(attr_src);
            let mut scope: Vec<(String, String)> = Vec::new();
            for (k, v) in &attrs {
                if k == "xmlns" {
                    scope.push((String::new(), v.clone()));
                } else if let Some(p) = k.strip_prefix("xmlns:") {
                    scope.push((p.to_string(), v.clone()));
                }
            }
            scopes.push(scope);
            let prefix = name.split_once(':').map_or("", |(p, _)| p);
            let ns = scopes
                .iter()
                .rev()
                .flatten()
                .find(|(p, _)| p == prefix)
                .map(|(_, u)| u.clone())
                .filter(|u| !u.is_empty())
                .or_else(|| (prefix == "xml").then(|| dom::XML_NS.to_string()));
            let el = d.create_element(name);
            d.elements[el].node.connected = false;
            d.elements[el].namespace_uri = ns;
            d.elements[el].xml = true;
            for (k, v) in &attrs {
                d.elements[el].set_attr(k, v);
            }
            d.elements[el].parse_class_attr();
            d.append_child(*stack.last().unwrap_or(&frag), el);
            d.elements[el].node.connected = false;
            if self_close {
                scopes.pop();
            } else {
                stack.push(el);
            }
            i += end + 1;
        }
    }
}

/// The index of the `>` that closes the tag at the start of `s`, skipping quoted attribute values.
fn tag_end(s: &str) -> usize {
    let mut quote: Option<char> = None;
    for (n, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return n,
            _ => {}
        }
    }
    s.len().saturating_sub(1)
}

/// `name="value"` pairs of a start tag, in source order, names as written, values entity-decoded.
fn xml_attrs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = s.trim_start();
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else { break };
        let name = rest[..eq].trim().to_string();
        let after = rest[eq + 1..].trim_start();
        let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            break;
        };
        let Some(close) = after[1..].find(q) else {
            break;
        };
        out.push((name, crate::dom::decode_html_entities(&after[1..1 + close])));
        rest = after[close + 2..].trim_start();
    }
    out
}
