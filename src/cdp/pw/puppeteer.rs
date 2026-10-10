//! Native stand-in for Puppeteer's injected `PuppeteerUtil` helper object: the CSS and text
//! query helpers, `createFunction`, `checkVisibility`, and pollers for `waitFor*`.
//!
//! Pollers here run the polled function once. The interpreted page cannot change between
//! polls (no timers, no mutation observers), so a function that is falsy at that point is
//! reported as a failed wait instead of waiting forever.

use super::eval::*;
use super::host::arg;
use super::value::*;
use std::rc::Rc;

impl Interp<'_> {
    fn element_or_root(&self, v: &V) -> Option<usize> {
        v.element()
    }

    /// Deepest elements whose text contains `needle` (Puppeteer's `textQuerySelectorAll`).
    fn text_query_all(&mut self, root: Option<usize>, needle: &str) -> Vec<usize> {
        fn walk(me: &Interp<'_>, el: usize, needle: &str, out: &mut Vec<usize>) {
            let kids: Vec<usize> = me
                .with_doc(|d| crate::cdp::dom::element_children(d, el))
                .unwrap_or_default();
            let before = out.len();
            for k in kids {
                let tag = me
                    .with_doc(|d| d.elements.get(k).map(|e| e.tag_name.to_ascii_lowercase()))
                    .flatten()
                    .unwrap_or_default();
                if matches!(tag.as_str(), "script" | "style" | "noscript" | "head") {
                    continue;
                }
                walk(me, k, needle, out);
            }
            if out.len() > before {
                return;
            }
            let full = me
                .with_doc(|d| super::host::text_content(d, el))
                .unwrap_or_default();
            if full.contains(needle) {
                out.push(el);
            }
        }
        let start = root.or_else(|| self.with_doc(|d| d.document_element).flatten());
        let mut out = Vec::new();
        if let Some(s) = start {
            walk(self, s, needle, &mut out);
        }
        out
    }

    fn el_array(items: Vec<usize>) -> V {
        V::array(
            items
                .into_iter()
                .map(|i| V::host(Host::Element(i)))
                .collect(),
        )
    }

    /// `::-p-text(...)`-style selectors, JSON-encoded by Puppeteer as
    /// `[[ [ part, ... ], combinator?, [ part, ... ] ]]` with parts either CSS strings or
    /// `{name, value}`. Only a single compound of CSS and `text` parts is supported.
    fn p_query(&mut self, root: Option<usize>, selector: &str) -> R<Vec<usize>> {
        let parsed: serde_json::Value = serde_json::from_str(selector)
            .map_err(|e| Ctl::Unsupported(format!("P-selector is not JSON: {e}")))?;
        let complexes = parsed.as_array().cloned().unwrap_or_default();
        let mut result: Vec<usize> = Vec::new();
        for complex in complexes {
            let compounds = complex.as_array().cloned().unwrap_or_default();
            if compounds.len() != 1 {
                return Err(Ctl::Unsupported("P-selectors with combinators".into()));
            }
            let mut css = String::new();
            let mut texts: Vec<String> = Vec::new();
            for part in compounds[0].as_array().cloned().unwrap_or_default() {
                match part {
                    serde_json::Value::String(s) => css.push_str(&s),
                    serde_json::Value::Object(o) => match o.get("name").and_then(|n| n.as_str()) {
                        Some("text") => texts.push(
                            o.get("value")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                        ),
                        Some(other) => {
                            return Err(Ctl::Unsupported(format!("P-selector ::-p-{other}")))
                        }
                        None => return Err(Ctl::Unsupported("malformed P-selector part".into())),
                    },
                    _ => return Err(Ctl::Unsupported("malformed P-selector part".into())),
                }
            }
            let mut found: Vec<usize> = if let Some(t) = texts.first() {
                self.text_query_all(root, t)
            } else {
                self.query(root, if css.is_empty() { "*" } else { &css }, true)?
            };
            if !texts.is_empty() && !css.is_empty() {
                let keep = self.query(root, &css, true)?;
                found.retain(|i| keep.contains(i));
            }
            for f in found {
                if !result.contains(&f) {
                    result.push(f);
                }
            }
        }
        Ok(result)
    }

    pub(super) fn puppeteer_construct(&mut self, name: &str, args: &[V]) -> R<V> {
        match name {
            "MutationPoller" | "RAFPoller" | "IntervalPoller" => {
                // The page cannot change between polls, so the condition is evaluated once.
                let f = arg(args, 0);
                let v = self.call(&f, V::Undef, vec![])?;
                let v = self.settle(v);
                Ok(V::object(vec![("__poller", V::Bool(true)), ("value", v)]))
            }
            other => Err(Ctl::Unsupported(format!("new PuppeteerUtil.{other}(...)"))),
        }
    }

    /// Methods of a poller object created by [`Self::puppeteer_construct`].
    pub(super) fn poller_method(&mut self, this: &V, name: &str) -> R<Option<V>> {
        match name {
            "__poller_start" => Ok(Some(V::Undef)),
            "__poller_stop" => Ok(Some(V::Undef)),
            "__poller_result" => {
                let v = this.own("value").unwrap_or(V::Undef);
                if v.truthy() {
                    Ok(Some(V::Obj(Obj::new(Kind::Promise(v)))))
                } else {
                    throw(
                        self,
                        "Error",
                        "Waiting failed: the condition was not met and webfold's page cannot change while waiting",
                    )
                }
            }
            _ => Ok(None),
        }
    }

    pub(super) fn puppeteer_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        Ok(Some(match name {
            "cssQuerySelector" | "pierceQuerySelector" => {
                let css = self.to_str(&arg(args, 1))?;
                let root = self.element_or_root(&a0);
                self.query(root, &css, false)?
                    .first()
                    .map_or(V::Null, |&i| V::host(Host::Element(i)))
            }
            "cssQuerySelectorAll" | "pierceQuerySelectorAll" => {
                let css = self.to_str(&arg(args, 1))?;
                let root = self.element_or_root(&a0);
                Self::el_array(self.query(root, &css, true)?)
            }
            "textQuerySelectorAll" => {
                let needle = self.to_str(&arg(args, 1))?;
                let root = self.element_or_root(&a0);
                Self::el_array(self.text_query_all(root, &needle))
            }
            "pQuerySelector" => {
                let sel = self.to_str(&arg(args, 1))?;
                let root = self.element_or_root(&a0);
                self.p_query(root, &sel)?
                    .first()
                    .map_or(V::Null, |&i| V::host(Host::Element(i)))
            }
            "pQuerySelectorAll" => {
                let sel = self.to_str(&arg(args, 1))?;
                let root = self.element_or_root(&a0);
                Self::el_array(self.p_query(root, &sel)?)
            }
            "createFunction" => {
                let src = self.to_str(&a0)?;
                self.eval_source(&src)?
            }
            "checkVisibility" => {
                let Some(i) = a0.element() else {
                    return Ok(Some(V::Bool(false)));
                };
                match arg(args, 1) {
                    V::Undef | V::Null => a0,
                    want => {
                        let vis = self.is_visible(i);
                        if want.truthy() == vis {
                            a0
                        } else {
                            V::Bool(false)
                        }
                    }
                }
            }
            other => return Err(Ctl::Unsupported(format!("PuppeteerUtil.{other}"))),
        }))
    }
}
