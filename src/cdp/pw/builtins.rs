//! Standard-library surface of the interpreted JavaScript subset: strings, arrays, numbers,
//! `Math`, `JSON`, `Object`, `Set`, `Map`, errors and regular expressions.

use super::eval::*;
use super::host::arg;
use super::stdlib::{parse_float, parse_int};
use super::value::*;
use std::rc::Rc;

pub(super) const GLOBALS: &[&str] = &[
    "Math",
    "JSON",
    "Object",
    "Array",
    "Number",
    "String",
    "Boolean",
    "Set",
    "Map",
    "Error",
    "TypeError",
    "RangeError",
    "SyntaxError",
    "Promise",
    "Date",
    "RegExp",
    "XMLSerializer",
    "Event",
    "CustomEvent",
    "parseInt",
    "parseFloat",
    "isNaN",
    "isFinite",
    "getComputedStyle",
    "Element",
    "HTMLElement",
    "Node",
    "Document",
    "Function",
    "Symbol",
    "URL",
    "WeakMap",
    "WeakSet",
    "HTMLInputElement",
    "HTMLSelectElement",
    "HTMLTextAreaElement",
    "HTMLLabelElement",
    "HTMLOptionElement",
    "ShadowRoot",
    "Text",
    "DocumentFragment",
    "Window",
    "SVGElement",
    "HTMLButtonElement",
    "HTMLAnchorElement",
    "HTMLFormElement",
    "HTMLImageElement",
    "IntersectionObserver",
];

/// Names that, read off a builtin value without being a data property, yield a bound method.
const METHODS: &[&str] = &[
    "push",
    "pop",
    "shift",
    "unshift",
    "slice",
    "splice",
    "concat",
    "join",
    "indexOf",
    "lastIndexOf",
    "includes",
    "map",
    "filter",
    "reduce",
    "forEach",
    "find",
    "findIndex",
    "findLast",
    "some",
    "every",
    "flat",
    "flatMap",
    "sort",
    "reverse",
    "keys",
    "values",
    "entries",
    "at",
    "fill",
    "toString",
    "charAt",
    "charCodeAt",
    "codePointAt",
    "startsWith",
    "endsWith",
    "trim",
    "trimStart",
    "trimEnd",
    "toLowerCase",
    "toUpperCase",
    "split",
    "replace",
    "replaceAll",
    "repeat",
    "padStart",
    "padEnd",
    "substring",
    "substr",
    "match",
    "matchAll",
    "search",
    "localeCompare",
    "normalize",
    "add",
    "has",
    "delete",
    "get",
    "set",
    "clear",
    "test",
    "exec",
    "toFixed",
    "hasOwnProperty",
    "call",
    "apply",
    "bind",
    "then",
    "catch",
    "finally",
    "valueOf",
    "toJSON",
    "toLowerCase",
];

/// Longest array the interpreter will build or resize to (elements). Larger requests are a
/// `RangeError`, as when V8 refuses an invalid length; the cap keeps an interpreted function
/// from allocating the server's memory.
pub(super) const MAX_ARRAY_LEN: usize = 1 << 22;
/// Longest string the interpreter will build (characters).
pub(super) const MAX_STRING_LEN: usize = 1 << 24;

impl Interp<'_> {
    /// Validate an array length coming from script: a finite whole number in `0..=MAX_ARRAY_LEN`.
    pub(super) fn array_len(&self, n: f64) -> R<usize> {
        if !n.is_finite() || n < 0.0 || n.fract() != 0.0 || n > MAX_ARRAY_LEN as f64 {
            return throw(self, "RangeError", "Invalid array length");
        }
        Ok(n as usize)
    }

    pub(super) fn check_string_len(&self, len: usize) -> R<()> {
        if len > MAX_STRING_LEN {
            return throw(self, "RangeError", "Invalid string length");
        }
        Ok(())
    }

    pub(super) fn make_regex(&mut self, src: &str, flags: &str) -> R {
        let mut pat = String::new();
        let mut inline = String::new();
        for f in flags.chars() {
            match f {
                'i' => inline.push('i'),
                'm' => inline.push('m'),
                's' => inline.push('s'),
                'g' | 'u' | 'd' => {}
                other => return Err(Ctl::Unsupported(format!("regex flag {other}"))),
            }
        }
        if !inline.is_empty() {
            pat.push_str(&format!("(?{inline})"));
        }
        pat.push_str(src);
        match regex::Regex::new(&pat) {
            Ok(re) => Ok(V::Obj(Obj::new(Kind::Regex(Rc::new(re), Rc::from(flags))))),
            Err(e) => Err(Ctl::Unsupported(format!("regular expression /{src}/: {e}"))),
        }
    }

    pub(super) fn global_ident(&mut self, n: &str) -> R {
        Ok(match n {
            "undefined" => V::Undef,
            "NaN" => V::Num(f64::NAN),
            "Infinity" => V::Num(f64::INFINITY),
            "globalThis" | "window" | "self" | "top" | "parent" => V::host(Host::Window),
            "document" => V::host(Host::Document),
            "console" => V::host(Host::Console),
            "location" => V::host(Host::Location),
            "navigator" => V::host(Host::Navigator),
            "performance" | "history" | "screen" => V::host(Host::Window),
            _ => match GLOBALS.iter().find(|g| **g == n) {
                Some(g) => V::host(Host::Global(g)),
                None => {
                    // bare window properties (`innerWidth`, `scrollY`, ...)
                    let w = V::host(Host::Window);
                    if matches!(
                        n,
                        "innerWidth"
                            | "innerHeight"
                            | "outerWidth"
                            | "outerHeight"
                            | "devicePixelRatio"
                            | "scrollX"
                            | "scrollY"
                            | "pageXOffset"
                            | "pageYOffset"
                            | "matchMedia"
                    ) {
                        return self.get_member(&w, n);
                    }
                    if matches!(
                        n,
                        "setTimeout"
                            | "setInterval"
                            | "clearTimeout"
                            | "clearInterval"
                            | "requestAnimationFrame"
                            | "cancelAnimationFrame"
                            | "requestIdleCallback"
                            | "queueMicrotask"
                            | "fetch"
                            | "XMLHttpRequest"
                            | "MutationObserver"
                            | "ResizeObserver"
                            | "WebSocket"
                            | "Worker"
                    ) {
                        return Err(Ctl::Unsupported(format!(
                            "{n}: timers, observers and network are not available to interpreted functions"
                        )));
                    }
                    return throw(self, "ReferenceError", &format!("{n} is not defined"));
                }
            },
        })
    }

    pub(super) fn instance_of(&mut self, a: &V, b: &V) -> bool {
        let Some(Host::Global(name)) = b.host_kind() else {
            return false;
        };
        let V::Obj(o) = a else { return false };
        let k = o.kind.borrow();
        match (&*k, name) {
            (Kind::Error, "Error") => true,
            (Kind::Error, n) => a
                .own("name")
                .is_some_and(|v| matches!(&v, V::Str(s) if &**s == n)),
            (Kind::Array(_), "Array" | "Object") => true,
            (Kind::Set(_), "Set" | "Object") => true,
            (Kind::Map(_), "Map" | "Object") => true,
            (Kind::Regex(..), "RegExp" | "Object") => true,
            (Kind::Func(_) | Kind::Bound(..), "Function" | "Object") => true,
            (Kind::Plain, "Object") => true,
            (Kind::Host(h), n) => match (h, n) {
                (Host::Element(_), "Element" | "HTMLElement" | "Node" | "Object") => true,
                (Host::Element(i), "HTMLInputElement") => self.tag_is(*i, "input"),
                (Host::Element(i), "HTMLSelectElement") => self.tag_is(*i, "select"),
                (Host::Element(i), "HTMLTextAreaElement") => self.tag_is(*i, "textarea"),
                (Host::Element(i), "HTMLLabelElement") => self.tag_is(*i, "label"),
                (Host::Element(i), "HTMLButtonElement") => self.tag_is(*i, "button"),
                (Host::Element(i), "HTMLAnchorElement") => self.tag_is(*i, "a"),
                (Host::Element(i), "HTMLFormElement") => self.tag_is(*i, "form"),
                (Host::Element(i), "HTMLImageElement") => self.tag_is(*i, "img"),
                (Host::Element(i), "SVGElement") => self
                    .with_doc(|d| d.elements.get(*i).and_then(|e| e.namespace_uri.clone()))
                    .flatten()
                    .is_some_and(|u| u.contains("svg")),
                (Host::Element(i), "HTMLOptionElement") => self.tag_is(*i, "option"),
                (Host::TextNode(_), "Node" | "Text" | "Object") => true,
                (Host::Document, "Document" | "Node" | "Object") => true,
                (Host::Window, "Window" | "Object") => true,
                _ => false,
            },
            _ => false,
        }
    }

    fn tag_is(&self, idx: usize, tag: &str) -> bool {
        self.engine
            .with_document(self.env.page, |d| {
                d.elements
                    .get(idx)
                    .is_some_and(|e| e.tag_name.eq_ignore_ascii_case(tag))
            })
            .unwrap_or(false)
    }

    pub(super) fn construct(&mut self, c: &V, args: Vec<V>) -> R {
        if let V::Obj(o) = c {
            let bound = match &*o.kind.borrow() {
                Kind::Bound(t, n) if matches!(t.host_kind(), Some(Host::PuppeteerUtil)) => {
                    Some(n.clone())
                }
                _ => None,
            };
            if let Some(n) = bound {
                return self.puppeteer_construct(&n, &args);
            }
        }
        let Some(Host::Global(name)) = c.host_kind() else {
            if c.is_function() {
                return Err(Ctl::Unsupported("`new` on a user function".into()));
            }
            return self.type_error("value is not a constructor");
        };
        match name {
            "Set" => {
                let mut items: Vec<V> = Vec::new();
                if let Some(src) = args.first().filter(|v| !v.is_nullish()) {
                    for v in self.iterate(src)? {
                        if !items.iter().any(|x| same_value_zero(x, &v)) {
                            items.push(v);
                        }
                    }
                }
                Ok(V::Obj(Obj::new(Kind::Set(items))))
            }
            "Map" => {
                let mut items: Vec<(V, V)> = Vec::new();
                if let Some(src) = args.first().filter(|v| !v.is_nullish()) {
                    for pair in self.iterate(src)? {
                        let kv = self.iterate(&pair)?;
                        items.push((arg(&kv, 0), arg(&kv, 1)));
                    }
                }
                Ok(V::Obj(Obj::new(Kind::Map(items))))
            }
            "Error" | "TypeError" | "RangeError" | "SyntaxError" => {
                let msg = match args.first() {
                    Some(v) if !matches!(v, V::Undef) => self.to_str(v)?,
                    _ => String::new(),
                };
                Ok(self.make_error(name, &msg))
            }
            "Array" => match args.as_slice() {
                [V::Num(n)] => Ok(V::array(vec![V::Undef; self.array_len(*n)?])),
                _ => Ok(V::array(args)),
            },
            "Object" => Ok(V::object(vec![])),
            "RegExp" => {
                let src = self.to_str(&arg(&args, 0))?;
                let flags = match args.get(1) {
                    Some(f) => self.to_str(f)?,
                    None => String::new(),
                };
                self.make_regex(&src, &flags)
            }
            "XMLSerializer" => Ok(V::host(Host::Global("XMLSerializer"))),
            "IntersectionObserver" => Ok(V::object(vec![("__io_cb", arg(&args, 0))])),
            "Promise" => {
                let p = V::Obj(Obj::new(Kind::Promise(V::Undef)));
                p.set_own("__state", V::str("pending"));
                let resolve = V::Obj(Obj::new(Kind::Bound(p.clone(), Rc::from("__resolve"))));
                let reject = V::Obj(Obj::new(Kind::Bound(p.clone(), Rc::from("__reject"))));
                let executor = arg(&args, 0);
                if let Err(Ctl::Throw(e)) = self.call(&executor, V::Undef, vec![resolve, reject]) {
                    *match &p {
                        V::Obj(o) => o.kind.borrow_mut(),
                        _ => return Ok(p),
                    } = Kind::Promise(e);
                    p.set_own("__state", V::str("rejected"));
                }
                Ok(p)
            }
            "Event" | "CustomEvent" => {
                let ty = self.to_str(&arg(&args, 0))?;
                let init = arg(&args, 1);
                let flag = |k: &str| init.own(k).is_some_and(|v| v.truthy());
                let e = V::object(vec![
                    ("type", V::str(&ty)),
                    ("bubbles", V::Bool(flag("bubbles"))),
                    ("cancelable", V::Bool(flag("cancelable"))),
                    ("composed", V::Bool(flag("composed"))),
                    ("detail", init.own("detail").unwrap_or(V::Null)),
                ]);
                Ok(e)
            }
            other => Err(Ctl::Unsupported(format!("new {other}(...)"))),
        }
    }

    /// Calling a global as a function: `String(x)`, `Number(x)`, `Boolean(x)`, `parseInt(...)`.
    pub(super) fn call_global(&mut self, name: &str, args: Vec<V>) -> R {
        let a = arg(&args, 0);
        match name {
            "String" => Ok(V::str(&if args.is_empty() {
                String::new()
            } else {
                self.to_str(&a)?
            })),
            "Number" => Ok(V::Num(if args.is_empty() {
                0.0
            } else {
                self.to_num(&a)?
            })),
            "Boolean" => Ok(V::Bool(a.truthy())),
            "parseInt" => {
                let s = self.to_str(&a)?;
                let radix = match args.get(1) {
                    Some(r) => self.to_num(r)? as u32,
                    None => 10,
                };
                Ok(V::Num(parse_int(&s, radix)))
            }
            "parseFloat" => {
                let s = self.to_str(&a)?;
                Ok(V::Num(parse_float(&s)))
            }
            "isNaN" => Ok(V::Bool(self.to_num(&a)?.is_nan())),
            "isFinite" => Ok(V::Bool(self.to_num(&a)?.is_finite())),
            "Error" | "TypeError" | "RangeError" | "SyntaxError" => self.construct(
                &V::host(Host::Global(
                    GLOBALS
                        .iter()
                        .find(|g| **g == name)
                        .copied()
                        .unwrap_or("Error"),
                )),
                args,
            ),
            "getComputedStyle" => match a.element() {
                Some(i) => Ok(V::host(Host::Style(i))),
                None => self.type_error("getComputedStyle needs an element"),
            },
            "Symbol" => Ok(V::str("Symbol()")),
            other => Err(Ctl::Unsupported(format!("call to {other}(...)"))),
        }
    }

    pub(super) fn get_member(&mut self, obj: &V, key: &str) -> R {
        match obj {
            V::Undef | V::Null => self.type_error(&format!(
                "Cannot read properties of {} (reading '{key}')",
                if matches!(obj, V::Null) {
                    "null"
                } else {
                    "undefined"
                }
            )),
            V::Str(s) => {
                if key == "length" {
                    return Ok(V::Num(s.encode_utf16().count() as f64));
                }
                if let Ok(i) = key.parse::<usize>() {
                    return Ok(s
                        .chars()
                        .nth(i)
                        .map_or(V::Undef, |c| V::str(&c.to_string())));
                }
                Ok(Self::bound_if_method(obj, key))
            }
            V::Num(_) | V::Bool(_) => Ok(Self::bound_if_method(obj, key)),
            V::Obj(o) => {
                enum Special {
                    Arr(Option<V>),
                    Size(usize),
                    Host(Host),
                    FuncName,
                    None,
                }
                let sp = match &*o.kind.borrow() {
                    Kind::Array(a) => {
                        if key == "length" {
                            Special::Arr(Some(V::Num(a.len() as f64)))
                        } else if let Ok(i) = key.parse::<usize>() {
                            Special::Arr(Some(a.get(i).cloned().unwrap_or(V::Undef)))
                        } else {
                            Special::Arr(None)
                        }
                    }
                    Kind::Set(a) if key == "size" => Special::Size(a.len()),
                    Kind::Map(a) if key == "size" => Special::Size(a.len()),
                    Kind::Host(h) => Special::Host(h.clone()),
                    Kind::Func(_) | Kind::Bound(..) if key == "name" => Special::FuncName,
                    _ => Special::None,
                };
                match sp {
                    Special::Arr(Some(v)) => return Ok(v),
                    Special::Size(n) => return Ok(V::Num(n as f64)),
                    Special::Host(h) => return self.host_get(&h, obj, key),
                    Special::FuncName => return Ok(V::str("")),
                    Special::Arr(None) | Special::None => {}
                }
                if let Some(v) = obj.own(key) {
                    return Ok(v);
                }
                // generators and pollers are plain data (so they survive in the handle
                // registry); their methods hang off marker properties
                if obj.own("__gen_items").is_some() && key == "next" {
                    return Ok(V::Obj(Obj::new(Kind::Bound(
                        obj.clone(),
                        Rc::from("__gen_next"),
                    ))));
                }
                if obj.own("__poller").is_some() && matches!(key, "start" | "stop" | "result") {
                    return Ok(V::Obj(Obj::new(Kind::Bound(
                        obj.clone(),
                        Rc::from(format!("__poller_{key}")),
                    ))));
                }
                Ok(Self::bound_if_method(obj, key))
            }
        }
    }

    fn bound_if_method(this: &V, key: &str) -> V {
        if METHODS.contains(&key) {
            V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from(key))))
        } else {
            V::Undef
        }
    }

    pub(super) fn set_member(&mut self, obj: &V, key: &str, v: V) -> R<()> {
        let V::Obj(o) = obj else {
            return self.type_error(&format!("Cannot set properties of {}", obj.type_of()));
        };
        let host = match &*o.kind.borrow() {
            Kind::Host(h) => Some(h.clone()),
            _ => None,
        };
        if let Some(h) = host {
            return self.host_set(&h, key, v);
        }
        let is_array = matches!(&*o.kind.borrow(), Kind::Array(_));
        if is_array {
            if let Ok(i) = key.parse::<usize>() {
                if i >= MAX_ARRAY_LEN {
                    return throw(self, "RangeError", "Invalid array length");
                }
                if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
                    if a.len() <= i {
                        a.resize(i + 1, V::Undef);
                    }
                    a[i] = v;
                }
                return Ok(());
            }
            if key == "length" {
                let n = self.to_num(&v)?;
                let len = self.array_len(n)?;
                if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
                    a.resize(len, V::Undef);
                }
                return Ok(());
            }
        }
        obj.set_own(key, v);
        Ok(())
    }

    // ─────────────────────────────── method dispatch ───────────────────────────────

    pub(super) fn builtin_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        if name == "toString"
            && matches!(this, V::Obj(_))
            && this.host_kind().is_none()
            && !this.is_array()
        {
            return Ok(Some(V::str(&self.to_str(this)?)));
        }
        if name == "call" || name == "apply" || name == "bind" {
            if this.is_function() {
                return self.function_method(this, name, args).map(Some);
            }
        }
        match this {
            V::Str(s) => self.string_method(s, name, args),
            V::Num(n) => self.number_method(*n, name, args),
            V::Bool(b) if name == "toString" => Ok(Some(V::str(&b.to_string()))),
            V::Obj(o) => {
                enum K {
                    Arr,
                    Set,
                    Map,
                    Regex(Rc<regex::Regex>, Rc<str>),
                    Host(Host),
                    Promise(V),
                    Plain,
                }
                let k = match &*o.kind.borrow() {
                    Kind::Array(_) => K::Arr,
                    Kind::Set(_) => K::Set,
                    Kind::Map(_) => K::Map,
                    Kind::Regex(r, f) => K::Regex(r.clone(), f.clone()),
                    Kind::Host(h) => K::Host(h.clone()),
                    Kind::Promise(v) => K::Promise(v.clone()),
                    _ => K::Plain,
                };
                match k {
                    K::Arr => self.array_method(this, name, args),
                    K::Set => self.set_method(this, name, args),
                    K::Map => self.map_method(this, name, args),
                    K::Regex(re, flags) => self.regex_method(&re, &flags, name, args),
                    K::Host(h) => self.host_method(&h, this, name, args),
                    K::Promise(inner) => {
                        let state = match this.own("__state") {
                            Some(V::Str(st)) => st.to_string(),
                            _ => "resolved".to_string(),
                        };
                        let settle_with = |v: V, st: &str| {
                            if let V::Obj(o) = this {
                                *o.kind.borrow_mut() = Kind::Promise(v);
                            }
                            this.set_own("__state", V::str(st));
                        };
                        match name {
                            "__resolve" => {
                                if state == "pending" {
                                    settle_with(arg(args, 0), "resolved");
                                }
                                Ok(Some(V::Undef))
                            }
                            "__reject" => {
                                if state == "pending" {
                                    settle_with(arg(args, 0), "rejected");
                                }
                                Ok(Some(V::Undef))
                            }
                            "then" | "catch" => {
                                let (on_ok, on_err) = if name == "then" {
                                    (arg(args, 0), arg(args, 1))
                                } else {
                                    (V::Undef, arg(args, 0))
                                };
                                let out = match (
                                    state.as_str(),
                                    on_ok.is_function(),
                                    on_err.is_function(),
                                ) {
                                    ("resolved", true, _) => {
                                        self.call(&on_ok, V::Undef, vec![inner])?
                                    }
                                    ("rejected", _, true) => {
                                        self.call(&on_err, V::Undef, vec![inner])?
                                    }
                                    _ => return Ok(Some(this.clone())),
                                };
                                Ok(Some(V::Obj(Obj::new(Kind::Promise(out)))))
                            }
                            "finally" => {
                                if let Some(f) = args.first().filter(|f| f.is_function()) {
                                    self.call(f, V::Undef, vec![])?;
                                }
                                Ok(Some(this.clone()))
                            }
                            _ => Ok(None),
                        }
                    }
                    K::Plain if this.own("__io_cb").is_some() => match name {
                        "observe" => {
                            let target = arg(args, 0);
                            let entry = self.intersection_entry(&target);
                            let cb = this.own("__io_cb").unwrap_or(V::Undef);
                            self.call(&cb, V::Undef, vec![V::array(vec![entry]), this.clone()])?;
                            Ok(Some(V::Undef))
                        }
                        "disconnect" | "unobserve" => Ok(Some(V::Undef)),
                        _ => Ok(None),
                    },
                    K::Plain if name == "next" && this.own("__gen_items").is_some() => {
                        self.builtin_method(this, "__gen_next", args)
                    }
                    K::Plain
                        if matches!(name, "start" | "stop" | "result")
                            && this.own("__poller").is_some() =>
                    {
                        self.poller_method(this, &format!("__poller_{name}"))
                    }
                    K::Plain if name.starts_with("__poller_") => self.poller_method(this, name),
                    K::Plain if name == "__gen_next" => {
                        let items = this
                            .own("__gen_items")
                            .and_then(|i| i.array_items())
                            .unwrap_or_default();
                        let pos = match this.own("__gen_pos") {
                            Some(V::Num(n)) => n as usize,
                            _ => 0,
                        };
                        let r = match items.get(pos) {
                            Some(v) => {
                                V::object(vec![("value", v.clone()), ("done", V::Bool(false))])
                            }
                            None => V::object(vec![("value", V::Undef), ("done", V::Bool(true))]),
                        };
                        this.set_own("__gen_pos", V::Num((pos + 1) as f64));
                        Ok(Some(r))
                    }
                    K::Plain => match name {
                        "hasOwnProperty" => {
                            let k = self.to_str(&arg(args, 0))?;
                            Ok(Some(V::Bool(this.own(&k).is_some())))
                        }
                        "valueOf" => Ok(Some(this.clone())),
                        "toJSON" => Ok(None),
                        _ => Ok(None),
                    },
                }
            }
            _ => Ok(None),
        }
    }

    fn intersection_entry(&mut self, target: &V) -> V {
        let (vw, vh) = self.env.viewport;
        let (sx, sy) = self.env.scroll;
        let rect = target.element().and_then(|i| self.rect_of(i));
        let (ratio, area) = match rect {
            Some(r) if r.w > 0 && r.h > 0 => {
                let ix = (r.x + r.w).min(sx + vw) - r.x.max(sx);
                let iy = (r.y + r.h).min(sy + vh) - r.y.max(sy);
                let inter = ix.max(0) * iy.max(0);
                (inter as f64 / (r.w * r.h) as f64, r.w * r.h)
            }
            _ => (0.0, 0),
        };
        V::object(vec![
            ("intersectionRatio", V::Num(ratio)),
            (
                "isIntersecting",
                V::Bool(ratio > 0.0 || (area == 0 && rect.is_some())),
            ),
            ("target", target.clone()),
        ])
    }

    fn function_method(&mut self, f: &V, name: &str, args: &[V]) -> R {
        match name {
            "call" => self.call(f, arg(args, 0), args.iter().skip(1).cloned().collect()),
            "apply" => {
                let list = match args.get(1) {
                    Some(a) if !a.is_nullish() => self.iterate(a)?,
                    _ => Vec::new(),
                };
                self.call(f, arg(args, 0), list)
            }
            _ => Err(Ctl::Unsupported("Function.prototype.bind".into())),
        }
    }
}
