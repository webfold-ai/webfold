//! Standard-library surface of the interpreted JavaScript subset: strings, arrays, numbers,
//! `Math`, `JSON`, `Object`, `Set`, `Map`, errors and regular expressions.

use super::eval::*;
use super::value::*;
use std::rc::Rc;

pub(super) const GLOBALS: &[&str] = &[
    "Math", "JSON", "Object", "Array", "Number", "String", "Boolean", "Set", "Map", "Error",
    "TypeError", "RangeError", "SyntaxError", "Promise", "Date", "RegExp", "XMLSerializer", "Event",
    "CustomEvent", "parseInt", "parseFloat", "isNaN", "isFinite", "getComputedStyle", "Element",
    "HTMLElement", "Node", "Document", "Function", "Symbol", "URL", "WeakMap", "WeakSet",
    "HTMLInputElement", "HTMLSelectElement", "HTMLTextAreaElement", "HTMLLabelElement",
    "HTMLOptionElement", "ShadowRoot", "Text", "DocumentFragment", "Window", "SVGElement",
    "HTMLButtonElement", "HTMLAnchorElement", "HTMLFormElement", "HTMLImageElement",
    "IntersectionObserver",
];

/// Names that, read off a builtin value without being a data property, yield a bound method.
const METHODS: &[&str] = &[
    "push", "pop", "shift", "unshift", "slice", "splice", "concat", "join", "indexOf", "lastIndexOf",
    "includes", "map", "filter", "reduce", "forEach", "find", "findIndex", "findLast", "some",
    "every", "flat", "flatMap", "sort", "reverse", "keys", "values", "entries", "at", "fill",
    "toString", "charAt", "charCodeAt", "codePointAt", "startsWith", "endsWith", "trim",
    "trimStart", "trimEnd", "toLowerCase", "toUpperCase", "split", "replace", "replaceAll",
    "repeat", "padStart", "padEnd", "substring", "substr", "match", "matchAll", "search",
    "localeCompare", "normalize", "add", "has", "delete", "get", "set", "clear", "test", "exec",
    "toFixed", "hasOwnProperty", "call", "apply", "bind", "then", "catch", "finally",
    "valueOf", "toJSON", "toLowerCase",
];

fn arg(args: &[V], i: usize) -> V {
    args.get(i).cloned().unwrap_or(V::Undef)
}

fn index_arg(n: f64, len: usize) -> usize {
    if n.is_nan() {
        return 0;
    }
    let len_f = len as f64;
    let v = if n < 0.0 { (len_f + n).max(0.0) } else { n.min(len_f) };
    v as usize
}

impl Interp<'_> {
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
            "navigator" | "performance" | "history" | "screen" => V::host(Host::Window),
            _ => match GLOBALS.iter().find(|g| **g == n) {
                Some(g) => V::host(Host::Global(g)),
                None => {
                    // bare window properties (`innerWidth`, `scrollY`, ...)
                    let w = V::host(Host::Window);
                    if matches!(
                        n,
                        "innerWidth" | "innerHeight" | "outerWidth" | "outerHeight" | "devicePixelRatio"
                            | "scrollX" | "scrollY" | "pageXOffset" | "pageYOffset" | "matchMedia"
                    ) {
                        return self.get_member(&w, n);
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
            (Kind::Error, n) => a.own("name").is_some_and(|v| matches!(&v, V::Str(s) if &**s == n)),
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
                Kind::Bound(t, n) if matches!(t.host_kind(), Some(Host::PuppeteerUtil)) => Some(n.clone()),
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
                [V::Num(n)] => Ok(V::array(vec![V::Undef; *n as usize])),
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
            "String" => Ok(V::str(&if args.is_empty() { String::new() } else { self.to_str(&a)? })),
            "Number" => Ok(V::Num(if args.is_empty() { 0.0 } else { self.to_num(&a)? })),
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
            "Error" | "TypeError" | "RangeError" | "SyntaxError" => {
                self.construct(&V::host(Host::Global(GLOBALS.iter().find(|g| **g == name).copied().unwrap_or("Error"))), args)
            }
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
                if matches!(obj, V::Null) { "null" } else { "undefined" }
            )),
            V::Str(s) => {
                if key == "length" {
                    return Ok(V::Num(s.encode_utf16().count() as f64));
                }
                if let Ok(i) = key.parse::<usize>() {
                    return Ok(s.chars().nth(i).map_or(V::Undef, |c| V::str(&c.to_string())));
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
                    return Ok(V::Obj(Obj::new(Kind::Bound(obj.clone(), Rc::from("__gen_next")))));
                }
                if obj.own("__poller").is_some() && matches!(key, "start" | "stop" | "result") {
                    return Ok(V::Obj(Obj::new(Kind::Bound(obj.clone(), Rc::from(format!("__poller_{key}"))))));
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
        if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
            if let Ok(i) = key.parse::<usize>() {
                if a.len() <= i {
                    a.resize(i + 1, V::Undef);
                }
                a[i] = v;
                return Ok(());
            }
            if key == "length" {
                if let V::Num(n) = v {
                    a.resize(n as usize, V::Undef);
                }
                return Ok(());
            }
        }
        obj.set_own(key, v);
        Ok(())
    }

    // ─────────────────────────────── method dispatch ───────────────────────────────

    pub(super) fn builtin_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        if name == "toString" && matches!(this, V::Obj(_)) && this.host_kind().is_none() && !this.is_array() {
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
                                let out = match (state.as_str(), on_ok.is_function(), on_err.is_function()) {
                                    ("resolved", true, _) => self.call(&on_ok, V::Undef, vec![inner])?,
                                    ("rejected", _, true) => self.call(&on_err, V::Undef, vec![inner])?,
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
                    K::Plain if matches!(name, "start" | "stop" | "result") && this.own("__poller").is_some() => {
                        self.poller_method(this, &format!("__poller_{name}"))
                    }
                    K::Plain if name.starts_with("__poller_") => self.poller_method(this, name),
                    K::Plain if name == "__gen_next" => {
                        let items = this.own("__gen_items").and_then(|i| i.array_items()).unwrap_or_default();
                        let pos = match this.own("__gen_pos") {
                            Some(V::Num(n)) => n as usize,
                            _ => 0,
                        };
                        let r = match items.get(pos) {
                            Some(v) => V::object(vec![("value", v.clone()), ("done", V::Bool(false))]),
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
            ("isIntersecting", V::Bool(ratio > 0.0 || (area == 0 && rect.is_some()))),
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

    fn number_method(&mut self, n: f64, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "toString" => match args.first() {
                Some(r) if !matches!(r, V::Undef) => {
                    let radix = self.to_num(r)? as u32;
                    if (2..=36).contains(&radix) && n.fract() == 0.0 {
                        V::str(&radix_string(n as i64, radix))
                    } else {
                        V::str(&num_to_string(n))
                    }
                }
                _ => V::str(&num_to_string(n)),
            },
            "toFixed" => {
                let d = match args.first() {
                    Some(v) => self.to_num(v)? as usize,
                    None => 0,
                };
                V::str(&format!("{n:.d$}"))
            }
            "valueOf" => V::Num(n),
            _ => return Ok(None),
        }))
    }

    fn string_method(&mut self, s: &Rc<str>, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        let chars: Vec<char> = s.chars().collect();
        let sarg = |me: &mut Self, v: &V| me.to_str(v);
        Ok(Some(match name {
            "toString" | "valueOf" | "toJSON" => V::Str(s.clone()),
            "charAt" => {
                let i = self.to_num(&a0)?;
                V::str(&chars.get(i.max(0.0) as usize).map(char::to_string).unwrap_or_default())
            }
            "charCodeAt" | "codePointAt" => {
                let i = self.to_num(&a0)?;
                chars.get(i.max(0.0) as usize).map_or(V::Num(f64::NAN), |c| V::Num(f64::from(*c as u32)))
            }
            "at" => {
                let i = self.to_num(&a0)?;
                let idx = if i < 0.0 { chars.len() as f64 + i } else { i };
                chars.get(idx.max(0.0) as usize).map_or(V::Undef, |c| V::str(&c.to_string()))
            }
            "startsWith" => V::Bool(s.starts_with(&sarg(self, &a0)?)),
            "endsWith" => V::Bool(s.ends_with(&sarg(self, &a0)?)),
            "includes" => V::Bool(s.contains(&sarg(self, &a0)?)),
            "indexOf" => {
                let needle = sarg(self, &a0)?;
                V::Num(s.find(&needle).map_or(-1.0, |b| s[..b].chars().count() as f64))
            }
            "lastIndexOf" => {
                let needle = sarg(self, &a0)?;
                V::Num(s.rfind(&needle).map_or(-1.0, |b| s[..b].chars().count() as f64))
            }
            "trim" => V::str(s.trim()),
            "trimStart" => V::str(s.trim_start()),
            "trimEnd" => V::str(s.trim_end()),
            "toLowerCase" | "toLocaleLowerCase" => V::str(&s.to_lowercase()),
            "toUpperCase" | "toLocaleUpperCase" => V::str(&s.to_uppercase()),
            "slice" | "substring" | "substr" => {
                let len = chars.len();
                let (start, end) = if name == "slice" {
                    let st = index_arg(self.to_num(&a0)?, len);
                    let en = match args.get(1) {
                        Some(v) if !matches!(v, V::Undef) => index_arg(self.to_num(v)?, len),
                        _ => len,
                    };
                    (st, en)
                } else if name == "substring" {
                    let clamp = |n: f64| if n.is_nan() { 0 } else { (n.max(0.0) as usize).min(len) };
                    let st = clamp(self.to_num(&a0)?);
                    let en = match args.get(1) {
                        Some(v) if !matches!(v, V::Undef) => clamp(self.to_num(v)?),
                        _ => len,
                    };
                    (st.min(en), st.max(en))
                } else {
                    let st = index_arg(self.to_num(&a0)?, len);
                    let n = match args.get(1) {
                        Some(v) if !matches!(v, V::Undef) => self.to_num(v)?.max(0.0) as usize,
                        _ => len,
                    };
                    (st, (st + n).min(len))
                };
                V::str(&if start < end { chars[start..end].iter().collect::<String>() } else { String::new() })
            }
            "split" => {
                let parts: Vec<String> = match &a0 {
                    V::Undef => vec![s.to_string()],
                    V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Regex(..)) => {
                        let re = match &*o.kind.borrow() {
                            Kind::Regex(r, _) => r.clone(),
                            _ => return Ok(None),
                        };
                        re.split(s).map(ToString::to_string).collect()
                    }
                    other => {
                        let sep = self.to_str(other)?;
                        if sep.is_empty() {
                            chars.iter().map(char::to_string).collect()
                        } else {
                            s.split(sep.as_str()).map(ToString::to_string).collect()
                        }
                    }
                };
                let mut items: Vec<V> = parts.iter().map(|p| V::str(p)).collect();
                if let Some(l) = args.get(1) {
                    items.truncate(self.to_num(l)? as usize);
                }
                V::array(items)
            }
            "repeat" => V::str(&s.repeat(self.to_num(&a0)?.max(0.0) as usize)),
            "padStart" | "padEnd" => {
                let target = self.to_num(&a0)?.max(0.0) as usize;
                let fill = match args.get(1) {
                    Some(f) => self.to_str(f)?,
                    None => " ".into(),
                };
                let cur = chars.len();
                if target <= cur || fill.is_empty() {
                    V::Str(s.clone())
                } else {
                    let pad: String = fill.chars().cycle().take(target - cur).collect();
                    V::str(&if name == "padStart" { format!("{pad}{s}") } else { format!("{s}{pad}") })
                }
            }
            "localeCompare" => {
                let other = sarg(self, &a0)?;
                V::Num(match s.as_ref().cmp(other.as_str()) {
                    std::cmp::Ordering::Less => -1.0,
                    std::cmp::Ordering::Equal => 0.0,
                    std::cmp::Ordering::Greater => 1.0,
                })
            }
            "normalize" => V::Str(s.clone()),
            "replace" | "replaceAll" => return self.string_replace(s, name == "replaceAll", args).map(Some),
            "match" | "matchAll" | "search" => return self.string_match(s, name, &a0),
            _ => return Ok(None),
        }))
    }

    fn regex_of(v: &V) -> Option<(Rc<regex::Regex>, Rc<str>)> {
        match v {
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Regex(r, f) => Some((r.clone(), f.clone())),
                _ => None,
            },
            _ => None,
        }
    }

    fn expand_replacement(tpl: &str, caps: &regex::Captures<'_>) -> String {
        let mut out = String::new();
        let cs: Vec<char> = tpl.chars().collect();
        let mut i = 0;
        while i < cs.len() {
            if cs[i] == '$' && i + 1 < cs.len() {
                let n = cs[i + 1];
                if n == '$' {
                    out.push('$');
                    i += 2;
                    continue;
                }
                if n == '&' {
                    out.push_str(caps.get(0).map_or("", |m| m.as_str()));
                    i += 2;
                    continue;
                }
                if let Some(d) = n.to_digit(10) {
                    out.push_str(caps.get(d as usize).map_or("", |m| m.as_str()));
                    i += 2;
                    continue;
                }
            }
            out.push(cs[i]);
            i += 1;
        }
        out
    }

    fn string_replace(&mut self, s: &Rc<str>, all: bool, args: &[V]) -> R {
        let pat = arg(args, 0);
        let rep = arg(args, 1);
        if let Some((re, flags)) = Self::regex_of(&pat) {
            let global = flags.contains('g') || all;
            let mut out = String::new();
            let mut last = 0;
            for caps in re.captures_iter(s) {
                let Some(m) = caps.get(0) else { continue };
                out.push_str(&s[last..m.start()]);
                if rep.is_function() {
                    let mut fargs: Vec<V> = (0..caps.len())
                        .map(|i| caps.get(i).map_or(V::Undef, |c| V::str(c.as_str())))
                        .collect();
                    fargs.push(V::Num(s[..m.start()].chars().count() as f64));
                    fargs.push(V::Str(s.clone()));
                    let r = self.call(&rep, V::Undef, fargs)?;
                    out.push_str(&self.to_str(&r)?);
                } else {
                    let t = self.to_str(&rep)?;
                    out.push_str(&Self::expand_replacement(&t, &caps));
                }
                last = m.end();
                if !global {
                    break;
                }
            }
            out.push_str(&s[last..]);
            return Ok(V::str(&out));
        }
        let needle = self.to_str(&pat)?;
        let mut out = String::new();
        let mut rest: &str = s;
        let mut done = false;
        while let Some(pos) = rest.find(&needle) {
            out.push_str(&rest[..pos]);
            if rep.is_function() {
                let r = self.call(&rep, V::Undef, vec![V::str(&needle)])?;
                out.push_str(&self.to_str(&r)?);
            } else {
                out.push_str(&self.to_str(&rep)?.replace("$&", &needle));
            }
            rest = &rest[pos + needle.len()..];
            done = true;
            if !all || needle.is_empty() {
                break;
            }
        }
        out.push_str(rest);
        let _ = done;
        Ok(V::str(&out))
    }

    fn string_match(&mut self, s: &Rc<str>, name: &str, a0: &V) -> R<Option<V>> {
        let (re, flags) = match Self::regex_of(a0) {
            Some(x) => x,
            None => {
                let src = regex::escape(&self.to_str(a0)?);
                let v = self.make_regex(&src, "")?;
                match Self::regex_of(&v) {
                    Some(x) => x,
                    None => return Ok(None),
                }
            }
        };
        Ok(Some(match name {
            "search" => V::Num(re.find(s).map_or(-1.0, |m| s[..m.start()].chars().count() as f64)),
            "match" if flags.contains('g') => {
                let all: Vec<V> = re.find_iter(s).map(|m| V::str(m.as_str())).collect();
                if all.is_empty() { V::Null } else { V::array(all) }
            }
            "match" => match re.captures(s) {
                Some(c) => captures_value(s, &c),
                None => V::Null,
            },
            _ => V::array(re.captures_iter(s).map(|c| captures_value(s, &c)).collect()),
        }))
    }

    fn regex_method(&mut self, re: &Rc<regex::Regex>, _flags: &str, name: &str, args: &[V]) -> R<Option<V>> {
        let s = self.to_str(&arg(args, 0))?;
        Ok(Some(match name {
            "test" => V::Bool(re.is_match(&s)),
            "exec" => match re.captures(&s) {
                Some(c) => captures_value(&s, &c),
                None => V::Null,
            },
            _ => return Ok(None),
        }))
    }

    fn array_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let items = this.array_items().unwrap_or_default();
        let a0 = arg(args, 0);
        let cb = |me: &mut Self, f: &V, i: usize, x: &V| -> R { me.call(f, V::Undef, vec![x.clone(), V::Num(i as f64), this.clone()]) };
        let mutate = |f: &mut dyn FnMut(&mut Vec<V>) -> V| -> V {
            if let V::Obj(o) = this {
                if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
                    return f(a);
                }
            }
            V::Undef
        };
        Ok(Some(match name {
            "push" => mutate(&mut |a| {
                a.extend(args.iter().cloned());
                V::Num(a.len() as f64)
            }),
            "pop" => mutate(&mut |a| a.pop().unwrap_or(V::Undef)),
            "shift" => mutate(&mut |a| if a.is_empty() { V::Undef } else { a.remove(0) }),
            "unshift" => mutate(&mut |a| {
                for (i, v) in args.iter().enumerate() {
                    a.insert(i, v.clone());
                }
                V::Num(a.len() as f64)
            }),
            "reverse" => mutate(&mut |a| {
                a.reverse();
                this.clone()
            }),
            "fill" => mutate(&mut |a| {
                for x in a.iter_mut() {
                    *x = a0.clone();
                }
                this.clone()
            }),
            "splice" => {
                let len = items.len();
                let start = index_arg(self.to_num(&a0)?, len);
                let del = match args.get(1) {
                    Some(v) => (self.to_num(v)?.max(0.0) as usize).min(len - start),
                    None => len - start,
                };
                let ins: Vec<V> = args.iter().skip(2).cloned().collect();
                let removed = mutate(&mut |a| {
                    let r: Vec<V> = a.splice(start..start + del, ins.clone()).collect();
                    V::array(r)
                });
                removed
            }
            "slice" => {
                let len = items.len();
                let st = index_arg(self.to_num(&a0)?, len);
                let en = match args.get(1) {
                    Some(v) if !matches!(v, V::Undef) => index_arg(self.to_num(v)?, len),
                    _ => len,
                };
                V::array(if st < en { items[st..en].to_vec() } else { Vec::new() })
            }
            "concat" => {
                let mut out = items;
                for a in args {
                    match a.array_items() {
                        Some(more) => out.extend(more),
                        None => out.push(a.clone()),
                    }
                }
                V::array(out)
            }
            "join" => {
                let sep = match args.first() {
                    Some(v) if !matches!(v, V::Undef) => self.to_str(v)?,
                    _ => ",".into(),
                };
                let mut parts = Vec::new();
                for x in &items {
                    parts.push(if x.is_nullish() { String::new() } else { self.to_str(x)? });
                }
                V::str(&parts.join(&sep))
            }
            "toString" => V::str(&self.to_str(this)?),
            "indexOf" => V::Num(items.iter().position(|x| strict_eq(x, &a0)).map_or(-1.0, |i| i as f64)),
            "lastIndexOf" => V::Num(items.iter().rposition(|x| strict_eq(x, &a0)).map_or(-1.0, |i| i as f64)),
            "includes" => V::Bool(items.iter().any(|x| same_value_zero(x, &a0))),
            "at" => {
                let i = self.to_num(&a0)?;
                let idx = if i < 0.0 { items.len() as f64 + i } else { i };
                items.get(idx.max(0.0) as usize).cloned().unwrap_or(V::Undef)
            }
            "keys" => V::array((0..items.len()).map(|i| V::Num(i as f64)).collect()),
            "values" => V::array(items),
            "entries" => V::array(items.into_iter().enumerate().map(|(i, x)| V::array(vec![V::Num(i as f64), x])).collect()),
            "forEach" => {
                for (i, x) in items.iter().enumerate() {
                    cb(self, &a0, i, x)?;
                }
                V::Undef
            }
            "map" => {
                let mut out = Vec::new();
                for (i, x) in items.iter().enumerate() {
                    out.push(cb(self, &a0, i, x)?);
                }
                V::array(out)
            }
            "filter" => {
                let mut out = Vec::new();
                for (i, x) in items.iter().enumerate() {
                    if cb(self, &a0, i, x)?.truthy() {
                        out.push(x.clone());
                    }
                }
                V::array(out)
            }
            "find" | "findIndex" | "findLast" => {
                let order: Vec<usize> = if name == "findLast" { (0..items.len()).rev().collect() } else { (0..items.len()).collect() };
                for i in order {
                    if cb(self, &a0, i, &items[i])?.truthy() {
                        return Ok(Some(if name == "findIndex" { V::Num(i as f64) } else { items[i].clone() }));
                    }
                }
                if name == "findIndex" { V::Num(-1.0) } else { V::Undef }
            }
            "some" => {
                for (i, x) in items.iter().enumerate() {
                    if cb(self, &a0, i, x)?.truthy() {
                        return Ok(Some(V::Bool(true)));
                    }
                }
                V::Bool(false)
            }
            "every" => {
                for (i, x) in items.iter().enumerate() {
                    if !cb(self, &a0, i, x)?.truthy() {
                        return Ok(Some(V::Bool(false)));
                    }
                }
                V::Bool(true)
            }
            "reduce" => {
                let mut iter = items.iter().enumerate();
                let mut acc = match args.get(1) {
                    Some(init) => init.clone(),
                    None => match iter.next() {
                        Some((_, x)) => x.clone(),
                        None => return self.type_error("Reduce of empty array with no initial value").map(Some),
                    },
                };
                for (i, x) in iter {
                    acc = self.call(&a0, V::Undef, vec![acc, x.clone(), V::Num(i as f64), this.clone()])?;
                }
                acc
            }
            "flat" => {
                let mut out = Vec::new();
                for x in items {
                    match x.array_items() {
                        Some(inner) => out.extend(inner),
                        None => out.push(x),
                    }
                }
                V::array(out)
            }
            "flatMap" => {
                let mut out = Vec::new();
                for (i, x) in items.iter().enumerate() {
                    let r = cb(self, &a0, i, x)?;
                    match r.array_items() {
                        Some(inner) => out.extend(inner),
                        None => out.push(r),
                    }
                }
                V::array(out)
            }
            "sort" => {
                let mut sorted = items;
                let mut err: Option<Ctl> = None;
                // insertion sort keeps the comparator's error handling simple and is stable
                for i in 1..sorted.len() {
                    let mut j = i;
                    while j > 0 {
                        let ord = if a0.is_function() {
                            match self.call(&a0, V::Undef, vec![sorted[j - 1].clone(), sorted[j].clone()]) {
                                Ok(v) => self.to_num(&v).unwrap_or(0.0),
                                Err(e) => {
                                    err = Some(e);
                                    break;
                                }
                            }
                        } else {
                            let (x, y) = (self.to_str(&sorted[j - 1])?, self.to_str(&sorted[j])?);
                            match x.cmp(&y) {
                                std::cmp::Ordering::Greater => 1.0,
                                _ => 0.0,
                            }
                        };
                        if ord > 0.0 {
                            sorted.swap(j - 1, j);
                            j -= 1;
                        } else {
                            break;
                        }
                    }
                    if err.is_some() {
                        break;
                    }
                }
                if let Some(e) = err {
                    return Err(e);
                }
                mutate(&mut |a| {
                    *a = sorted.clone();
                    this.clone()
                })
            }
            _ => return Ok(None),
        }))
    }

    fn set_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        let V::Obj(o) = this else { return Ok(None) };
        let snapshot = match &*o.kind.borrow() {
            Kind::Set(a) => a.clone(),
            _ => return Ok(None),
        };
        Ok(Some(match name {
            "has" => V::Bool(snapshot.iter().any(|x| same_value_zero(x, &a0))),
            "add" => {
                if !snapshot.iter().any(|x| same_value_zero(x, &a0)) {
                    if let Kind::Set(a) = &mut *o.kind.borrow_mut() {
                        a.push(a0);
                    }
                }
                this.clone()
            }
            "delete" => {
                let had = snapshot.iter().any(|x| same_value_zero(x, &a0));
                if let Kind::Set(a) = &mut *o.kind.borrow_mut() {
                    a.retain(|x| !same_value_zero(x, &a0));
                }
                V::Bool(had)
            }
            "clear" => {
                if let Kind::Set(a) = &mut *o.kind.borrow_mut() {
                    a.clear();
                }
                V::Undef
            }
            "values" | "keys" => V::array(snapshot),
            "entries" => V::array(snapshot.into_iter().map(|x| V::array(vec![x.clone(), x])).collect()),
            "forEach" => {
                for x in snapshot {
                    self.call(&a0, V::Undef, vec![x.clone(), x, this.clone()])?;
                }
                V::Undef
            }
            _ => return Ok(None),
        }))
    }

    fn map_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        let V::Obj(o) = this else { return Ok(None) };
        let snapshot = match &*o.kind.borrow() {
            Kind::Map(a) => a.clone(),
            _ => return Ok(None),
        };
        Ok(Some(match name {
            "has" => V::Bool(snapshot.iter().any(|(k, _)| same_value_zero(k, &a0))),
            "get" => snapshot.iter().find(|(k, _)| same_value_zero(k, &a0)).map_or(V::Undef, |(_, v)| v.clone()),
            "set" => {
                if let Kind::Map(m) = &mut *o.kind.borrow_mut() {
                    let v = arg(args, 1);
                    match m.iter_mut().find(|(k, _)| same_value_zero(k, &a0)) {
                        Some(slot) => slot.1 = v,
                        None => m.push((a0, v)),
                    }
                }
                this.clone()
            }
            "delete" => {
                let had = snapshot.iter().any(|(k, _)| same_value_zero(k, &a0));
                if let Kind::Map(m) = &mut *o.kind.borrow_mut() {
                    m.retain(|(k, _)| !same_value_zero(k, &a0));
                }
                V::Bool(had)
            }
            "clear" => {
                if let Kind::Map(m) = &mut *o.kind.borrow_mut() {
                    m.clear();
                }
                V::Undef
            }
            "keys" => V::array(snapshot.into_iter().map(|(k, _)| k).collect()),
            "values" => V::array(snapshot.into_iter().map(|(_, v)| v).collect()),
            "entries" => V::array(snapshot.into_iter().map(|(k, v)| V::array(vec![k, v])).collect()),
            "forEach" => {
                for (k, v) in snapshot {
                    self.call(&a0, V::Undef, vec![v, k, this.clone()])?;
                }
                V::Undef
            }
            _ => return Ok(None),
        }))
    }

    /// Methods of the global namespaces (`Math.max`, `Object.keys`, `JSON.stringify`, ...).
    pub(super) fn global_method(&mut self, g: &str, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        Ok(Some(match (g, name) {
            ("Math", _) => {
                let nums: Vec<f64> = {
                    let mut v = Vec::new();
                    for a in args {
                        v.push(self.to_num(a)?);
                    }
                    v
                };
                let x = nums.first().copied().unwrap_or(f64::NAN);
                V::Num(match name {
                    "max" => nums.iter().copied().fold(f64::NEG_INFINITY, |a, b| if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) }),
                    "min" => nums.iter().copied().fold(f64::INFINITY, |a, b| if a.is_nan() || b.is_nan() { f64::NAN } else { a.min(b) }),
                    "floor" => x.floor(),
                    "ceil" => x.ceil(),
                    "round" => (x + 0.5).floor(),
                    "trunc" => x.trunc(),
                    "abs" => x.abs(),
                    "sqrt" => x.sqrt(),
                    "pow" => x.powf(nums.get(1).copied().unwrap_or(f64::NAN)),
                    "sign" => if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { x },
                    "random" => 0.5,
                    _ => return Ok(None),
                })
            }
            ("JSON", "stringify") => {
                let mut visiting = 0;
                match self.json_stringify(&a0, &mut visiting)? {
                    Some(s) => V::str(&s),
                    None => V::Undef,
                }
            }
            ("JSON", "parse") => {
                let s = self.to_str(&a0)?;
                match serde_json::from_str::<serde_json::Value>(&s) {
                    Ok(j) => json_to_v(&j),
                    Err(e) => return throw(self, "SyntaxError", &e.to_string()).map(Some),
                }
            }
            ("Object", "keys") => V::array(self.own_entries(&a0).into_iter().map(|(k, _)| V::str(&k)).collect()),
            ("Object", "values") => V::array(self.own_entries(&a0).into_iter().map(|(_, v)| v).collect()),
            ("Object", "entries") => V::array(
                self.own_entries(&a0)
                    .into_iter()
                    .map(|(k, v)| V::array(vec![V::str(&k), v]))
                    .collect(),
            ),
            ("Object", "assign") => {
                for src in args.iter().skip(1) {
                    for (k, v) in self.own_entries(src) {
                        a0.set_own(&k, v);
                    }
                }
                a0
            }
            ("Object", "fromEntries") => {
                let o = V::object(vec![]);
                for pair in self.iterate(&a0)? {
                    let kv = self.iterate(&pair)?;
                    let k = self.to_str(&arg(&kv, 0))?;
                    o.set_own(&k, arg(&kv, 1));
                }
                o
            }
            ("Object", "freeze" | "seal") => a0,
            ("Array", "isArray") => V::Bool(a0.is_array()),
            ("Array", "from") => {
                let items = match &a0 {
                    V::Obj(_) if !a0.is_array() && a0.host_kind().is_none() && !matches!(&a0, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Set(_) | Kind::Map(_))) => {
                        // array-likes: {length: n}
                        match a0.own("length") {
                            Some(V::Num(n)) => vec![V::Undef; n as usize],
                            _ => Vec::new(),
                        }
                    }
                    _ => self.iterate(&a0)?,
                };
                match args.get(1).filter(|f| f.is_function()) {
                    Some(f) => {
                        let mut out = Vec::new();
                        for (i, x) in items.into_iter().enumerate() {
                            out.push(self.call(f, V::Undef, vec![x, V::Num(i as f64)])?);
                        }
                        V::array(out)
                    }
                    None => V::array(items),
                }
            }
            ("Array", "of") => V::array(args.to_vec()),
            ("Number", "isFinite") => V::Bool(matches!(a0, V::Num(n) if n.is_finite())),
            ("Number", "isInteger") => V::Bool(matches!(a0, V::Num(n) if n.is_finite() && n.fract() == 0.0)),
            ("Number", "isNaN") => V::Bool(matches!(a0, V::Num(n) if n.is_nan())),
            ("Number", "parseFloat") | ("Number", "parseInt") => return self.call_global(&format!("{}{}", &name[..1], &name[1..]), args.to_vec()).map(Some),
            ("String", "fromCharCode") => {
                let mut s = String::new();
                for a in args {
                    s.push(char::from_u32(self.to_num(a)? as u32).unwrap_or('\u{fffd}'));
                }
                V::str(&s)
            }
            ("Date", "now") => V::Num(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0.0, |d| d.as_millis() as f64),
            ),
            ("Promise", "resolve") => V::Obj(Obj::new(Kind::Promise(a0))),
            ("Promise", "all") => {
                let items = self.iterate(&a0)?;
                V::Obj(Obj::new(Kind::Promise(V::array(items.into_iter().map(|x| self.settle(x)).collect()))))
            }
            _ => return Ok(None),
        }))
    }

    fn json_stringify(&mut self, v: &V, depth: &mut usize) -> R<Option<String>> {
        *depth += 1;
        if *depth > 60 {
            return throw(self, "TypeError", "Converting circular structure to JSON");
        }
        let out = match v {
            V::Undef => None,
            V::Null => Some("null".to_string()),
            V::Bool(b) => Some(b.to_string()),
            V::Num(n) => Some(if n.is_finite() { num_to_string(*n) } else { "null".into() }),
            V::Str(s) => Some(serde_json::to_string(&**s).unwrap_or_else(|_| "\"\"".into())),
            V::Obj(_) if v.is_function() => None,
            V::Obj(_) => {
                if let Some(items) = v.array_items() {
                    let mut parts = Vec::new();
                    for x in &items {
                        parts.push(self.json_stringify(x, depth)?.unwrap_or_else(|| "null".into()));
                    }
                    Some(format!("[{}]", parts.join(",")))
                } else if v.host_kind().is_some() {
                    Some("{}".to_string())
                } else {
                    let mut parts = Vec::new();
                    for (k, x) in self.own_entries(v) {
                        if let Some(s) = self.json_stringify(&x, depth)? {
                            parts.push(format!("{}:{s}", serde_json::to_string(&k).unwrap_or_default()));
                        }
                    }
                    Some(format!("{{{}}}", parts.join(",")))
                }
            }
        };
        *depth -= 1;
        Ok(out)
    }
}

fn captures_value(s: &str, c: &regex::Captures<'_>) -> V {
    let items: Vec<V> = (0..c.len())
        .map(|i| c.get(i).map_or(V::Undef, |m| V::str(m.as_str())))
        .collect();
    let arr = V::array(items);
    if let Some(m) = c.get(0) {
        arr.set_own("index", V::Num(s[..m.start()].chars().count() as f64));
    }
    arr
}

pub(super) fn json_to_v(j: &serde_json::Value) -> V {
    match j {
        serde_json::Value::Null => V::Null,
        serde_json::Value::Bool(b) => V::Bool(*b),
        serde_json::Value::Number(n) => V::Num(n.as_f64().unwrap_or(f64::NAN)),
        serde_json::Value::String(s) => V::str(s),
        serde_json::Value::Array(a) => V::array(a.iter().map(json_to_v).collect()),
        serde_json::Value::Object(o) => {
            let obj = V::object(vec![]);
            for (k, v) in o {
                obj.set_own(k, json_to_v(v));
            }
            obj
        }
    }
}

fn parse_int(s: &str, radix: u32) -> f64 {
    let t = s.trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let (radix, t) = if (radix == 16 || radix == 10) && (t.starts_with("0x") || t.starts_with("0X")) {
        (16, &t[2..])
    } else {
        (if (2..=36).contains(&radix) { radix } else { 10 }, t)
    };
    let digits: String = t.chars().take_while(|c| c.is_digit(radix)).collect();
    if digits.is_empty() {
        return f64::NAN;
    }
    let mut n = 0f64;
    for c in digits.chars() {
        n = n * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0));
    }
    if neg { -n } else { n }
}

fn parse_float(s: &str) -> f64 {
    let t = s.trim();
    let mut end = 0;
    let mut seen_dot = false;
    let mut seen_e = false;
    for (i, c) in t.char_indices() {
        let ok = c.is_ascii_digit()
            || (i == 0 && (c == '-' || c == '+'))
            || (c == '.' && !seen_dot && !seen_e)
            || ((c == 'e' || c == 'E') && !seen_e && i > 0)
            || ((c == '-' || c == '+') && matches!(t[..i].chars().last(), Some('e' | 'E')));
        if !ok {
            break;
        }
        seen_dot |= c == '.';
        seen_e |= c == 'e' || c == 'E';
        end = i + c.len_utf8();
    }
    t[..end].parse::<f64>().unwrap_or(f64::NAN)
}

fn radix_string(mut n: i64, radix: u32) -> String {
    if n == 0 {
        return "0".into();
    }
    let neg = n < 0;
    n = n.abs();
    let mut out = Vec::new();
    while n > 0 {
        out.push(char::from_digit((n % i64::from(radix)) as u32, radix).unwrap_or('0'));
        n /= i64::from(radix);
    }
    if neg {
        out.push('-');
    }
    out.iter().rev().collect()
}
