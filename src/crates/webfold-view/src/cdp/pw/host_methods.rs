//! Host objects (part 2): the methods of `document`, `window`, elements and class lists.

use super::eval::*;
use super::host::arg;
use super::value::*;
use crate::cdp::input::{is_submit_control, owner_form};
use crate::dom::Document;
use crate::layout::ElementRect;
use crate::webmcp::ImperativeTool;
use serde_json::{json, Value as Json};

impl Interp<'_> {
    // ───────────────────────────── methods ─────────────────────────────

    pub(super) fn host_method(
        &mut self,
        h: &Host,
        this: &V,
        name: &str,
        args: &[V],
    ) -> R<Option<V>> {
        match h {
            Host::Remote(p, inner) => self.remote_call(*p, inner, name, args),
            Host::Element(i) => self.element_method(*i, this, name, args),
            Host::Document => self.document_method(name, args),
            Host::Window | Host::Navigator => self.window_method(name, args),
            Host::ModelContext => self.model_context_method(name, args),
            Host::Global(g) => {
                if let Some(v) = self.global_method(g, name, args)? {
                    return Ok(Some(v));
                }
                if *g == "XMLSerializer" && name == "serializeToString" {
                    let node = arg(args, 0);
                    return Ok(Some(match node.host_kind() {
                        Some(Host::Element(i)) => {
                            V::str(&self.with_doc(|d| d.outer_html(i)).unwrap_or_default())
                        }
                        Some(Host::Document) => {
                            V::str(&self.with_doc(Document::serialize_html).unwrap_or_default())
                        }
                        _ if matches!(node.own("nodeType"), Some(V::Num(n)) if n == 10.0) => {
                            V::str("<!DOCTYPE html>")
                        }
                        _ => {
                            return Err(Ctl::Unsupported("XMLSerializer on this node type".into()))
                        }
                    }));
                }
                Ok(None)
            }
            Host::ClassList(i) => self.classlist_method(*i, name, args),
            Host::Style(i) if name == "setProperty" => {
                let n = self.to_str(&arg(args, 0))?;
                let v = self.to_str(&arg(args, 1))?;
                self.style_update(
                    *i,
                    &n.to_ascii_lowercase(),
                    if v.is_empty() { None } else { Some(v) },
                );
                Ok(Some(V::Undef))
            }
            Host::Style(i) if name == "removeProperty" => {
                let n = self.to_str(&arg(args, 0))?;
                self.style_update(*i, &n.to_ascii_lowercase(), None);
                Ok(Some(V::Undef))
            }
            Host::Style(i) if name == "getPropertyValue" && this.own("%computed").is_some() => {
                let n = self.to_str(&arg(args, 0))?;
                let cs = self.computed(*i);
                Ok(Some(V::str(
                    &crate::css::initial::value_of(&cs, &n).unwrap_or_default(),
                )))
            }
            // `style.getPropertyPriority("color")`: `"important"` for a declaration written with `!important`
            Host::Style(i) if name == "getPropertyPriority" => {
                if this.own("%computed").is_some() {
                    return Ok(Some(V::str("")));
                }
                let n = self.to_str(&arg(args, 0))?.to_ascii_lowercase();
                let important = self
                    .inline_decls(*i)
                    .into_iter()
                    .find(|(k, _)| *k == n)
                    .is_some_and(|(_, v)| v.contains("!important"));
                Ok(Some(V::str(if important { "important" } else { "" })))
            }
            // `style.item(0)`: the name of the n-th declaration
            Host::Style(i) if name == "item" => {
                let at = self.to_num(&arg(args, 0))?;
                let n = self
                    .inline_decls(*i)
                    .into_iter()
                    .nth(at.max(0.0) as usize)
                    .map_or(String::new(), |(k, _)| k);
                Ok(Some(V::str(&n)))
            }
            Host::Style(i) if name == "getPropertyValue" => {
                let n = self.to_str(&arg(args, 0))?.to_ascii_lowercase();
                Ok(Some(V::str(
                    &self
                        .inline_decls(*i)
                        .into_iter()
                        .find(|(k, _)| *k == n)
                        .map_or(String::new(), |(_, v)| v),
                )))
            }
            Host::Console => {
                self.console_call(name, args)?;
                Ok(Some(V::Undef))
            }
            Host::Selection => Ok(match name {
                "removeAllRanges" | "addRange" | "empty" | "removeRange" => Some(V::Undef),
                "toString" => Some(V::str("")),
                _ => None,
            }),
            Host::TextNode(t) => {
                let t = *t;
                let a0 = arg(args, 0);
                let value = self
                    .with_doc(|d| d.nodes.get(t).map(|n| n.node_value.clone()))
                    .flatten()
                    .unwrap_or_default();
                let chars: Vec<char> = value.chars().collect();
                let int =
                    |me: &mut Self, v: &V| -> R<usize> { Ok(me.to_num(v)?.max(0.0) as usize) };
                Ok(match name {
                    "contains" => Some(V::Bool(
                        matches!(a0.host_kind(), Some(Host::TextNode(x)) if x == t),
                    )),
                    "substringData" => {
                        let (off, n) = (int(self, &a0)?, int(self, &arg(args, 1))?);
                        Some(V::str(&chars.iter().skip(off).take(n).collect::<String>()))
                    }
                    "appendData" => {
                        let s = self.to_str(&a0)?;
                        self.set_text_data(t, format!("{value}{s}"));
                        Some(V::Undef)
                    }
                    "insertData" => {
                        let (off, s) = (
                            int(self, &a0)?.min(chars.len()),
                            self.to_str(&arg(args, 1))?,
                        );
                        let new: String = chars[..off].iter().collect::<String>()
                            + &s
                            + &chars[off..].iter().collect::<String>();
                        self.set_text_data(t, new);
                        Some(V::Undef)
                    }
                    "deleteData" | "replaceData" => {
                        let (off, n) =
                            (int(self, &a0)?.min(chars.len()), int(self, &arg(args, 1))?);
                        let end = (off + n).min(chars.len());
                        let ins = if name == "replaceData" {
                            self.to_str(&arg(args, 2))?
                        } else {
                            String::new()
                        };
                        let new: String = chars[..off].iter().collect::<String>()
                            + &ins
                            + &chars[end..].iter().collect::<String>();
                        self.set_text_data(t, new);
                        Some(V::Undef)
                    }
                    "splitText" => {
                        let off = int(self, &a0)?;
                        if off > chars.len() {
                            return throw(
                                self,
                                "IndexSizeError",
                                "The offset is larger than the Text node's length.",
                            )
                            .map(Some);
                        }
                        let (head, tail): (String, String) =
                            (chars[..off].iter().collect(), chars[off..].iter().collect());
                        let node = self.create_text_node_v(&tail);
                        self.set_text_data(t, head);
                        if let Some(p) = self
                            .with_doc(|d| d.nodes.get(t).and_then(|n| n.parent))
                            .flatten()
                        {
                            let next = self.text_sibling(t, 1);
                            self.dom_insert(
                                p,
                                &node,
                                if matches!(next, V::Null) {
                                    None
                                } else {
                                    Some(&next)
                                },
                            )?;
                        }
                        Some(node)
                    }
                    "remove" => {
                        self.dom_remove_self(&V::host(Host::TextNode(t)));
                        Some(V::Undef)
                    }
                    "cloneNode" => Some(self.dom_clone(&V::host(Host::TextNode(t)), false)),
                    // ChildNode on a text or comment node: `node.before(x)`, `node.after(x)`, `node.replaceWith(x)`
                    "before" | "after" | "replaceWith" => {
                        let me = V::host(Host::TextNode(t));
                        let parent = self
                            .with_doc(|d| d.nodes.get(t).and_then(|n| n.parent))
                            .flatten();
                        if let Some(p) = parent {
                            let mut nodes = Vec::new();
                            for a in args {
                                if Self::child_ref_of(a).is_some() {
                                    nodes.push(a.clone());
                                } else {
                                    let s = self.to_str(a)?;
                                    nodes.push(self.create_text_node_v(&s));
                                }
                            }
                            let anchor = if name == "before" {
                                Some(me.clone())
                            } else {
                                match self.text_sibling(t, 1) {
                                    V::Null => None,
                                    sib => Some(sib),
                                }
                            };
                            for n in &nodes {
                                self.dom_insert(p, n, anchor.as_ref())?;
                            }
                            if name == "replaceWith" {
                                self.dom_remove_self(&me);
                            }
                        }
                        Some(V::Undef)
                    }
                    "normalize" | "isEqualNode" | "isSameNode" => Some(V::Bool(
                        matches!(a0.host_kind(), Some(Host::TextNode(x)) if x == t),
                    )),
                    "addEventListener" | "removeEventListener" => Some(V::Undef),
                    _ => None,
                })
            }
            Host::Location => self.location_method(name, args),
            Host::Storage(local) => self.storage_method(*local, name, args),
            Host::History => self.history_method(name, args),
            Host::Performance => self.performance_method(name, args),
            other => self.special_method(other, this, name, args),
        }
    }

    pub(super) fn classlist_method(&mut self, i: usize, name: &str, args: &[V]) -> R<Option<V>> {
        let cur = self.attr(i, "class").unwrap_or_default();
        let mut classes: Vec<String> = cur.split_whitespace().map(ToString::to_string).collect();
        let tok = if args.is_empty() {
            String::new()
        } else {
            self.to_str(&args[0])?
        };
        Ok(Some(match name {
            "contains" => V::Bool(classes.contains(&tok)),
            // `add(...tokens)` and `remove(...tokens)` take every argument, in order
            "add" | "remove" => {
                let mut tokens = Vec::new();
                for a in args {
                    tokens.push(self.to_str(a)?);
                }
                if name == "add" {
                    for t in tokens {
                        if !classes.contains(&t) {
                            classes.push(t);
                        }
                    }
                } else {
                    classes.retain(|c| !tokens.contains(c));
                }
                self.set_attr(i, "class", Some(classes.join(" ")));
                V::Undef
            }
            "toggle" => {
                let had = classes.contains(&tok);
                let want = args
                    .get(1)
                    .filter(|v| !matches!(v, V::Undef))
                    .map_or(!had, V::truthy);
                if want && !had {
                    classes.push(tok);
                } else if !want {
                    classes.retain(|c| *c != tok);
                }
                self.set_attr(i, "class", Some(classes.join(" ")));
                V::Bool(want)
            }
            // `replace(old, new)`: false (and no change) when `old` is absent; otherwise `old` becomes `new`
            "replace" => {
                let new = self.to_str(&arg(args, 1))?;
                if !classes.contains(&tok) {
                    return Ok(Some(V::Bool(false)));
                }
                if classes.contains(&new) {
                    classes.retain(|c| *c != tok);
                } else {
                    classes = classes
                        .into_iter()
                        .map(|c| if c == tok { new.clone() } else { c })
                        .collect();
                }
                self.set_attr(i, "class", Some(classes.join(" ")));
                V::Bool(true)
            }
            "item" => {
                let n = self.to_num(&arg(args, 0))? as usize;
                classes.get(n).map_or(V::Null, |c| V::str(c))
            }
            "toString" => V::str(&cur),
            _ => return Ok(None),
        }))
    }

    /// `navigator.modelContext`: the WebMCP imperative registry of the page. Each method
    /// validates its argument, then updates the registry the engine keeps for the page.
    pub(super) fn model_context_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        match name {
            "registerTool" => {
                let tool = self.imperative_tool(&arg(args, 0))?;
                let result = self.with_registry(|reg| reg.register(tool));
                self.registry_result(result)?;
                Ok(Some(V::Undef))
            }
            "unregisterTool" => {
                let tool = self.to_str(&arg(args, 0))?;
                let result = self.with_registry(|reg| reg.unregister(&tool));
                self.registry_result(result)?;
                Ok(Some(V::Undef))
            }
            "provideContext" => {
                let context = arg(args, 0);
                let listed = self.get_member(&context, "tools")?;
                let mut tools = Vec::new();
                for entry in self.iterate(&listed)? {
                    tools.push(self.imperative_tool(&entry)?);
                }
                let result = self.with_registry(|reg| reg.provide(tools));
                self.registry_result(result)?;
                Ok(Some(V::Undef))
            }
            _ => Ok(None),
        }
    }

    /// Run `f` over the page's imperative registry.
    fn with_registry<T>(
        &mut self,
        f: impl FnOnce(&mut crate::webmcp::ImperativeRegistry) -> Result<T, String>,
    ) -> Result<T, String> {
        let page = self.env.page;
        match self.engine.model_context_mut(page) {
            Some(registry) => f(registry),
            None => Err("the page has no WebMCP registry".to_string()),
        }
    }

    /// A registry refusal is thrown to the page as an `Error`.
    fn registry_result<T>(&self, result: Result<T, String>) -> R<T> {
        result.map_err(|message| Ctl::Throw(self.make_error("Error", &message)))
    }

    /// Build a tool from a `{name, description, inputSchema?, execute}` object. `execute` must be
    /// a function written in the page, since its source text is what is kept for later calls.
    fn imperative_tool(&mut self, spec: &V) -> R<ImperativeTool> {
        let name = self.get_member(spec, "name")?;
        let V::Str(name) = name else {
            return self.type_error("tool name must be a string");
        };
        let description = self.get_member(spec, "description")?;
        let V::Str(description) = description else {
            return self.type_error("tool description must be a string");
        };
        let schema = self.get_member(spec, "inputSchema")?;
        let input_schema: Json = if schema.is_nullish() {
            json!({"type": "object", "properties": {}})
        } else {
            let plain = super::detach(&schema).and_then(|j| super::to_plain(&j));
            match plain {
                Ok(value) => value,
                Err(message) => return self.type_error(&message),
            }
        };
        let execute = self.get_member(spec, "execute")?;
        let Some(source) = function_source(&execute) else {
            return self.type_error("execute must be a function written in the page");
        };
        Ok(ImperativeTool {
            name: name.to_string(),
            description: description.to_string(),
            input_schema,
            execute: source,
        })
    }

    /// A page value as the binding protocol reads it (`Playwright.serializeAsCallArgument`'s input).
    fn to_binding_value(&mut self, v: &V, depth: usize) -> crate::engine::cdp_hooks::JsVal {
        use crate::engine::cdp_hooks::JsVal;
        match v {
            V::Undef => JsVal::Undefined,
            V::Null => JsVal::Null,
            V::Bool(b) => JsVal::Bool(*b),
            V::Num(x) if x.is_nan() => JsVal::NaN,
            V::Num(x) if *x == f64::INFINITY => JsVal::PosInf,
            V::Num(x) if *x == f64::NEG_INFINITY => JsVal::NegInf,
            V::Num(x) if *x == 0.0 && x.is_sign_negative() => JsVal::NegZero,
            V::Num(x) => JsVal::Num(*x),
            V::Str(s) => JsVal::Str(s.to_string()),
            _ if v.is_function() => JsVal::Function,
            _ if depth > 16 => JsVal::Null,
            _ => match v.array_items() {
                Some(items) => JsVal::Array(
                    items
                        .iter()
                        .map(|i| self.to_binding_value(i, depth + 1))
                        .collect(),
                ),
                None => JsVal::Object(
                    self.own_entries(v)
                        .into_iter()
                        .map(|(k, x)| (k, self.to_binding_value(&x, depth + 1)))
                        .collect(),
                ),
            },
        }
    }

    pub(super) fn window_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "postMessage" => {
                let page = self.env.page;
                self.post_message_to(page, args)?;
                V::Undef
            }
            "getComputedStyle" => match arg(args, 0).element() {
                Some(i) if matches!(args.get(1), Some(V::Str(p)) if p.starts_with(':')) => {
                    let p = self.to_str(&arg(args, 1))?;
                    self.pseudo_element_style(i, &p)
                }
                Some(i) => {
                    // window.getComputedStyle and Typed OM must read the same
                    // cascaded declarations as the unqualified global function.
                    let style = V::host(Host::Style(i));
                    style.set_own("%computed", V::Bool(true));
                    style
                }
                None => {
                    return self
                        .type_error("getComputedStyle needs an element")
                        .map(Some)
                }
            },
            "matchMedia" => {
                let q = self.to_str(&arg(args, 0))?;
                let m = crate::css::MediaQueryList::parse(&q).matches(&self.env.media);
                // A MediaQueryList with the listener API pages feature-test (`"addEventListener" in mql`, then the
                // legacy `addListener`). `matches` is the answer for this viewport and media emulation at the moment of
                // the call; the engine's viewport does not change on its own, so listeners are kept but never fire.
                let make = self.eval_source(
                    "(m, q) => { const l = []; return { matches: m, media: q, onchange: null, \
                     addEventListener(t, f) { if (t === 'change' && typeof f === 'function' && !l.includes(f)) l.push(f); }, \
                     removeEventListener(t, f) { const i = l.indexOf(f); if (i >= 0) l.splice(i, 1); }, \
                     addListener(f) { this.addEventListener('change', f); }, \
                     removeListener(f) { this.removeEventListener('change', f); }, \
                     dispatchEvent() { return true; } }; }",
                )?;
                self.call(&make, V::Undef, vec![V::Bool(m), V::str(&q)])?
            }
            "getSelection" => V::host(Host::Selection),
            "open" => {
                let target = match args.first() {
                    Some(v) if !matches!(v, V::Undef) => self.to_str(v)?,
                    _ => "about:blank".to_string(),
                };
                let name = match args.get(1) {
                    Some(v) if !matches!(v, V::Undef) => self.to_str(v)?,
                    _ => "_blank".to_string(),
                };
                let url = if target == "about:blank" {
                    target
                } else {
                    crate::cdp::input::resolve_url(&self.env.url, &target)
                };
                let page = self.env.page;
                self.engine
                    .note(page, crate::engine::PageNote::WindowOpen(url, name));
                V::Null
            }
            "eval" => self.indirect_eval(&arg(args, 0))?,
            "now" => V::Num(0.0),
            "focus" | "blur" => V::Undef,
            "skipWaiting" => self.promise_resolved(V::Undef),
            "scrollTo" | "scrollBy" | "scroll" => {
                // `(x, y)` or `{left, top}`
                let a0 = arg(args, 0);
                let (dx, dy) = if matches!(a0, V::Obj(_)) {
                    let get = |me: &mut Self, k: &str| -> R<Option<f64>> {
                        match a0.own(k) {
                            Some(V::Undef) | None => Ok(None),
                            Some(v) => me.to_num(&v).map(Some),
                        }
                    };
                    (get(self, "left")?, get(self, "top")?)
                } else {
                    (Some(self.to_num(&a0)?), Some(self.to_num(&arg(args, 1))?))
                };
                let (cx, cy) = self.env.scroll;
                let relative = name == "scrollBy";
                let want = |cur: i64, d: Option<f64>| -> Option<i64> {
                    d.filter(|v| v.is_finite())
                        .map(|v| if relative { cur + v as i64 } else { v as i64 })
                        .or(Some(cur))
                };
                let (vw, vh) = self.env.viewport;
                let (content_w, content_h) = self.layout().1;
                let x = want(cx, dx).unwrap_or(cx).clamp(0, (content_w - vw).max(0));
                let y = want(cy, dy).unwrap_or(cy).clamp(0, (content_h - vh).max(0));
                self.scroll_request = Some((x, y));
                self.env.scroll = (x, y);
                V::Undef
            }
            "alert" | "confirm" | "prompt" => self.dialog_call(name, args)?,
            "fetch" => self.fetch_call(args)?,
            "setTimeout" | "setInterval" => {
                let f = arg(args, 0);
                if !f.is_function() {
                    return Err(Ctl::Unsupported(format!(
                        "window.{name} with a string callback"
                    )));
                }
                let delay = self.to_num(&arg(args, 1))?;
                let rest = args.iter().skip(2).cloned().collect();
                V::Num(self.add_timer(
                    f,
                    if delay.is_nan() { 0.0 } else { delay },
                    rest,
                    name == "setInterval",
                ))
            }
            "requestAnimationFrame" | "requestIdleCallback" => {
                let f = arg(args, 0);
                let delay = if name == "requestAnimationFrame" {
                    16.0
                } else {
                    1.0
                };
                V::Num(self.add_timer(f, delay, vec![V::Num(0.0)], false))
            }
            "clearTimeout" | "clearInterval" | "cancelAnimationFrame" => {
                if let V::Num(n) = arg(args, 0) {
                    self.clear_timer(n);
                }
                V::Undef
            }
            "queueMicrotask" => {
                let f = arg(args, 0);
                self.w().jobs.push_back(super::world::Job::Call {
                    f,
                    this: V::Undef,
                    args: vec![],
                });
                V::Undef
            }
            "addEventListener" => {
                let ty = self.to_str(&arg(args, 0))?;
                self.add_listener(super::world::Tgt::Window, &ty, arg(args, 1), &arg(args, 2));
                V::Undef
            }
            "removeEventListener" => {
                let ty = self.to_str(&arg(args, 0))?;
                self.remove_listener(
                    &super::world::Tgt::Window,
                    &ty,
                    &arg(args, 1),
                    &arg(args, 2),
                );
                V::Undef
            }
            "dispatchEvent" => {
                V::Bool(self.dispatch_event_world(super::world::Tgt::Window, &arg(args, 0))?)
            }
            // A binding of the page (`Runtime.addBinding`, Playwright's `exposeFunction`): the call is
            // routed by the page's binding model, with the arguments as the page computed them.
            n if self.engine.page_has_binding(self.env.page, n) => {
                let values: Vec<_> = args.iter().map(|a| self.to_binding_value(a, 0)).collect();
                let page = self.env.page;
                match self.engine.call_page_binding(page, n, values) {
                    Some(Ok(())) | None => V::Undef,
                    Some(Err(e)) => {
                        return throw(self, "Error", e.strip_prefix("TypeError: ").unwrap_or(&e))
                            .map(Some)
                    }
                }
            }
            _ => return Ok(None),
        }))
    }

    pub(super) fn document_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        if let Some(v) = self.document_dom_method(name, args)? {
            return Ok(Some(v));
        }
        let a0 = arg(args, 0);
        Ok(Some(match name {
            "open" => {
                self.w().doc_buf = Some(String::new());
                V::host(Host::Document)
            }
            "write" | "writeln" => {
                let mut text = String::new();
                for a in args {
                    text.push_str(&self.to_str(a)?);
                }
                if name == "writeln" {
                    text.push('\n');
                }
                self.w()
                    .doc_buf
                    .get_or_insert_with(String::new)
                    .push_str(&text);
                V::Undef
            }
            "close" => {
                if let Some(html) = self.w().doc_buf.take() {
                    self.mutate(|d| {
                        let base = d.base_uri.clone();
                        *d = crate::headless::build_document(&html, &base);
                    });
                    self.dom_note(super::world::DomEv::Doc);
                }
                V::Undef
            }
            "getElementById" => {
                let id = self.to_str(&a0)?;
                self.with_doc(|d| d.get_element_by_id(&id))
                    .flatten()
                    .map_or(V::Null, |i| self.elem(i))
            }
            "querySelector" => {
                let css = self.to_str(&a0)?;
                self.query(None, &css, false)?
                    .first()
                    .map_or(V::Null, |&i| self.elem(i))
            }
            "querySelectorAll" => {
                let css = self.to_str(&a0)?;
                V::array(
                    self.query(None, &css, true)?
                        .into_iter()
                        .map(|i| self.elem(i))
                        .collect(),
                )
            }
            "getElementsByTagNameNS" => {
                let n = self.to_str(&a0)?;
                let local = self.to_str(&arg(args, 1))?;
                let found = self.elements_by_ns(None, &n, &local);
                V::array(found.into_iter().map(|i| self.elem(i)).collect())
            }
            "getElementsByTagName" => {
                let t = self.to_str(&a0)?;
                let list = self.elements_by_tag(None, &t);
                V::array(list.into_iter().map(|i| self.elem(i)).collect())
            }
            "getElementsByClassName" => {
                let c = self.to_str(&a0)?;
                let css = c
                    .split_whitespace()
                    .map(|x| format!(".{x}"))
                    .collect::<String>();
                V::array(
                    self.query(None, &css, true)?
                        .into_iter()
                        .map(|i| self.elem(i))
                        .collect(),
                )
            }
            "elementFromPoint" | "elementsFromPoint" => {
                let (x, y) = (self.to_num(&a0)?, self.to_num(&arg(args, 1))?);
                let hit = self.hit_test(x, y);
                if name == "elementFromPoint" {
                    hit.map_or(V::Null, |i| self.elem(i))
                } else {
                    V::array(
                        self.hit_stack(x, y)
                            .into_iter()
                            .map(|i| self.elem(i))
                            .collect(),
                    )
                }
            }
            "hasFocus" => V::Bool(self.env.has_focus),
            "getSelection" => V::host(Host::Selection),
            "contains" => match a0.element() {
                Some(i) => V::Bool(self.is_connected(i)),
                None => V::Bool(false),
            },
            "getRootNode" => V::host(Host::Document),
            "addEventListener" => {
                let ty = self.to_str(&a0)?;
                self.add_listener(
                    super::world::Tgt::Document,
                    &ty,
                    arg(args, 1),
                    &arg(args, 2),
                );
                V::Undef
            }
            "removeEventListener" => {
                let ty = self.to_str(&a0)?;
                self.remove_listener(
                    &super::world::Tgt::Document,
                    &ty,
                    &arg(args, 1),
                    &arg(args, 2),
                );
                V::Undef
            }
            "dispatchEvent" => {
                V::Bool(self.dispatch_event_world(super::world::Tgt::Document, &a0)?)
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
            .filter(|r| {
                px >= r.x as f64
                    && px < (r.x + r.w) as f64
                    && py >= r.y as f64
                    && py < (r.y + r.h) as f64
            })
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

    pub(super) fn element_method(
        &mut self,
        i: usize,
        this: &V,
        name: &str,
        args: &[V],
    ) -> R<Option<V>> {
        if let Some(v) = self.element_dom_method(i, this, name, args)? {
            return Ok(Some(v));
        }
        if let Some(v) = self.element_ns_method(i, name, args)? {
            return Ok(Some(v));
        }
        let a0 = arg(args, 0);
        Ok(Some(match name {
            "getAttributeNode" => {
                let n = self.to_str(&a0)?;
                let n = self.attr_key(i, &n);
                match self.content_attr(i, &n) {
                    Some(v) => V::object(vec![
                        ("name", V::str(&n)),
                        ("localName", V::str(&n)),
                        ("value", V::str(&v)),
                        ("nodeValue", V::str(&v)),
                        ("nodeType", V::Num(2.0)),
                        ("specified", V::Bool(true)),
                        ("ownerElement", self.elem(i)),
                    ]),
                    None => V::Null,
                }
            }
            "getAttribute" => {
                let n = self.to_str(&a0)?;
                let n = self.attr_key(i, &n);
                self.content_attr(i, &n).map_or(V::Null, |v| V::str(&v))
            }
            "hasAttribute" => {
                let n = self.to_str(&a0)?;
                let n = self.attr_key(i, &n);
                V::Bool(self.content_attr(i, &n).is_some())
            }
            "getAttributeNames" => V::array(
                self.with_doc(|d| {
                    d.elements
                        .get(i)
                        .map(|e| e.attrs().map(|(k, _)| V::str(k)).collect::<Vec<_>>())
                })
                .flatten()
                .unwrap_or_default(),
            ),
            "hasAttributes" => V::Bool(
                self.with_doc(|d| {
                    d.elements
                        .get(i)
                        .is_some_and(|e| e.attributes.iter().next().is_some())
                })
                .unwrap_or(false),
            ),
            "setAttribute" => {
                let n = self.to_str(&a0)?;
                let n = self.attr_key(i, &n);
                let v = self.to_str(&arg(args, 1))?;
                self.set_attr(i, &n, Some(v));
                V::Undef
            }
            "removeAttribute" => {
                let n = self.to_str(&a0)?;
                let n = self.attr_key(i, &n);
                self.set_attr(i, &n, None);
                V::Undef
            }
            "querySelector" => {
                let css = self.to_str(&a0)?;
                self.query(Some(i), &css, false)?
                    .first()
                    .map_or(V::Null, |&e| self.elem(e))
            }
            "querySelectorAll" => {
                let css = self.to_str(&a0)?;
                V::array(
                    self.query(Some(i), &css, true)?
                        .into_iter()
                        .map(|e| self.elem(e))
                        .collect(),
                )
            }
            "getElementsByTagName" => {
                let t = self.to_str(&a0)?;
                let list = self.elements_by_tag(Some(i), &t);
                V::array(list.into_iter().map(|e| self.elem(e)).collect())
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
                    let p = self
                        .with_doc(|d| d.nodes.get(t).and_then(|n| n.parent))
                        .flatten();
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
            "getClientRects" => {
                // an element that generates no box (`display: none`, not in the document) has no rectangles
                if self.rect_of(i).is_some_and(|r| r.w > 0 || r.h > 0) || self.is_visible(i) {
                    V::array(vec![self.rect_object(i)])
                } else {
                    V::array(vec![])
                }
            }
            "checkVisibility" => V::Bool(self.is_visible(i)),
            "getAnimations" | "getElementsByClassName" => V::array(vec![]),
            "focus" => {
                let page = self.env.page;
                self.engine
                    .focus_element(page, i)
                    .map_err(|e| Ctl::Throw(self.make_error("Error", &e)))?;
                V::Undef
            }
            "blur" => {
                let page = self.env.page;
                self.engine
                    .blur_element(page, i)
                    .map_err(|e| Ctl::Throw(self.make_error("Error", &e)))?;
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
                let ok = self.dispatch_event_world(super::world::Tgt::Element(i), &a0)?;
                self.layout = None;
                V::Bool(ok)
            }
            "addEventListener" => {
                let ty = self.to_str(&a0)?;
                self.add_listener(
                    super::world::Tgt::Element(i),
                    &ty,
                    arg(args, 1),
                    &arg(args, 2),
                );
                V::Undef
            }
            "removeEventListener" => {
                let ty = self.to_str(&a0)?;
                self.remove_listener(
                    &super::world::Tgt::Element(i),
                    &ty,
                    &arg(args, 1),
                    &arg(args, 2),
                );
                V::Undef
            }
            "toString" => V::str(&self.host_to_string(&Host::Element(i))),
            "submit" | "requestSubmit" | "reset" if self.tag(i) == "form" => {
                self.form_method(i, name, args)?
            }
            "click" => {
                // a checkbox or radio changes state before its listeners run, and goes back if one of them cancels the click
                let undo = self.toggle_before_click(i);
                let ev = self.make_event("click", true, true, vec![("detail".into(), V::Num(1.0))]);
                let not_prevented =
                    self.dispatch_event_world(super::world::Tgt::Element(i), &ev)?;
                if not_prevented {
                    self.click_default_action(i, undo.is_some())?;
                } else if let Some(u) = undo {
                    self.undo_toggle(&u);
                }
                V::Undef
            }
            "remove"
            | "appendChild"
            | "insertBefore"
            | "cloneNode"
            | "setPointerCapture"
            | "releasePointerCapture"
            | "attachShadow" => {
                return Err(Ctl::Unsupported(format!(
                    "element.{name}() is not available to interpreted functions"
                )));
            }
            _ => {
                let _ = this;
                return Ok(None);
            }
        }))
    }
}

/// Source text of a closure created by the page, as a standalone function expression.
fn function_source(v: &V) -> Option<String> {
    match v {
        V::Obj(o) => match &*o.kind.borrow() {
            Kind::Func(closure) => Some(closure.def.source.to_string()),
            _ => None,
        },
        _ => None,
    }
}

impl Interp<'_> {
    fn link_ancestor_download(&self, i: usize) -> Option<String> {
        let mut cur = Some(i);
        while let Some(e) = cur {
            let el = self.with_doc(|d| {
                d.elements.get(e).map(|x| {
                    (
                        x.tag_name.to_ascii_lowercase(),
                        x.attr("download").map(str::to_string),
                        x.node.parent,
                    )
                })
            })??;
            if el.0 == "a" || el.0 == "area" {
                return el.1;
            }
            cur = el.2;
        }
        None
    }

    /// What activating `i` does besides running listeners: follow a link, toggle a checkbox or radio.
    /// `form.submit()`, `form.requestSubmit([submitter])` and `form.reset()`. `submit()` sends the form without an event;
    /// `requestSubmit()` fires `submit` first and sends only when no listener cancelled it; `reset()` fires `reset`.
    /// The sending itself is a navigation the CDP server performs once the script's call returns.
    fn form_method(&mut self, form: usize, name: &str, args: &[V]) -> R<V> {
        let page = self.env.page;
        match name {
            "submit" => self.engine.request_form_submit(page, form, None),
            "requestSubmit" => {
                let submitter = arg(args, 0)
                    .element()
                    .filter(|&s| self.with_doc(|d| is_submit_control(d, s)).unwrap_or(false));
                let ev = self.make_event("submit", true, true, Vec::new());
                if self.dispatch_event_world(super::world::Tgt::Element(form), &ev)? {
                    self.engine.request_form_submit(page, form, submitter);
                }
            }
            _ => {
                let ev = self.make_event("reset", true, true, Vec::new());
                if self.dispatch_event_world(super::world::Tgt::Element(form), &ev)? {
                    self.form_reset(form);
                }
            }
        }
        Ok(V::Undef)
    }

    fn click_default_action(&mut self, i: usize, toggled: bool) -> R<()> {
        enum Plan {
            FileInput(usize),
            Link(String),
            Toggle(usize),
            Submit(usize, usize),
            None,
        }
        let plan = self
            .with_doc(|d| {
                let mut cur = Some(i);
                while let Some(e) = cur {
                    let Some(el) = d.elements.get(e) else { break };
                    let tag = el.tag_name.to_ascii_lowercase();
                    if matches!(tag.as_str(), "a" | "area") {
                        if let Some(h) = el.attr("href") {
                            return Plan::Link(h.to_string());
                        }
                    }
                    if tag == "input" && el.attr("disabled").is_none() {
                        match el
                            .attr("type")
                            .unwrap_or("text")
                            .to_ascii_lowercase()
                            .as_str()
                        {
                            "checkbox" => return Plan::Toggle(e),
                            "radio" => return Plan::Toggle(e),
                            "file" => return Plan::FileInput(e),
                            "submit" | "image" => {
                                return owner_form(d, e).map_or(Plan::None, |f| Plan::Submit(f, e));
                            }
                            _ => return Plan::None,
                        }
                    }
                    if tag == "button" && el.attr("disabled").is_none() && is_submit_control(d, e) {
                        return owner_form(d, e).map_or(Plan::None, |f| Plan::Submit(f, e));
                    }
                    cur = el.node.parent;
                }
                Plan::None
            })
            .unwrap_or(Plan::None);
        match plan {
            Plan::Link(h) => {
                let url = crate::cdp::input::resolve_url(&self.env.url, &h);
                let download = self
                    .attr(i, "download")
                    .or_else(|| self.link_ancestor_download(i));
                match download {
                    Some(name) => {
                        let page = self.env.page;
                        self.engine.request_download(page, &url, &name);
                    }
                    None => self.navigate_or_hash(&url, false)?,
                }
            }
            Plan::FileInput(e) => {
                let multiple = self.attr(e, "multiple").is_some();
                let page = self.env.page;
                self.engine
                    .note(page, crate::engine::PageNote::FileChooser(e, multiple));
            }
            Plan::Toggle(e) => {
                // the state changed before the click (see `toggle_before_click`); the events follow it
                if toggled {
                    for ty in ["input", "change"] {
                        let ev = self.make_event(ty, true, false, vec![]);
                        self.dispatch_event_world(super::world::Tgt::Element(e), &ev)?;
                    }
                }
            }
            Plan::Submit(f, submitter) => {
                // a click on a submit button fires `submit` on its form; the form is sent unless a listener cancelled it
                let page = self.env.page;
                let ev = self.make_event("submit", true, true, Vec::new());
                if self.dispatch_event_world(super::world::Tgt::Element(f), &ev)? {
                    self.engine.request_form_submit(page, f, Some(submitter));
                }
            }
            Plan::None => {}
        }
        Ok(())
    }
}
