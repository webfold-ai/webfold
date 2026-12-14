//! The object model: prototype chains, accessor properties, constructors and classes, symbols and the iteration
//! protocol, and the `Object` statics that inspect or change them.

use super::eval::*;
use super::host::arg;
use super::value::*;
use std::rc::Rc;

/// A property found on an object or its prototype chain.
pub(super) enum Found {
    Data(V),
    Accessor { get: Option<V>, set: Option<V> },
}

/// Key strings of the well-known symbols.
pub(super) const SYM_ITERATOR: &str = "@@1";
pub(super) const SYM_ASYNC_ITERATOR: &str = "@@2";
pub(super) const SYM_TO_PRIMITIVE: &str = "@@3";
pub(super) const SYM_TO_STRING_TAG: &str = "@@4";
pub(super) const SYM_HAS_INSTANCE: &str = "@@5";

const MAX_CHAIN: usize = 500;

pub(super) fn is_symbol_key(k: &str) -> bool {
    k.starts_with("@@")
}

pub(super) fn is_internal_key(k: &str) -> bool {
    k.starts_with('%') || k.starts_with("@@")
}

fn is_index_key(k: &str) -> Option<u64> {
    if k.is_empty() || (k.len() > 1 && k.starts_with('0')) || k.len() > 15 {
        return None;
    }
    k.parse::<u64>().ok()
}

impl Interp<'_> {
    // ───────────────────────────── lookup ─────────────────────────────

    pub(super) fn proto_of(&self, v: &V) -> Option<V> {
        match v {
            V::Obj(o) => o.proto.borrow().clone(),
            _ => None,
        }
    }

    /// Find `key` on `obj` or its prototype chain.
    pub(super) fn find_prop(&mut self, obj: &V, key: &str) -> Option<Found> {
        let mut cur = obj.clone();
        for _ in 0..MAX_CHAIN {
            let V::Obj(o) = &cur else { return None };
            if let Some(v) = o
                .props
                .borrow()
                .iter()
                .find(|(k, _)| &**k == key)
                .map(|(_, v)| v.clone())
            {
                return Some(Found::Data(v));
            }
            if let Some(a) = o.accessors.borrow().iter().find(|a| &*a.key == key) {
                return Some(Found::Accessor {
                    get: a.get.clone(),
                    set: a.set.clone(),
                });
            }
            let next = self.chain_proto(&cur);
            match next {
                Some(p @ V::Obj(_)) => cur = p,
                _ => return None,
            }
        }
        None
    }

    /// `obj[key]` through the chain, running a getter with `receiver` as `this`.
    pub(super) fn get_chain(&mut self, obj: &V, key: &str, receiver: &V) -> R<Option<V>> {
        match self.find_prop(obj, key) {
            Some(Found::Data(v)) => Ok(Some(v)),
            Some(Found::Accessor { get: Some(g), .. }) => {
                Ok(Some(self.call(&g, receiver.clone(), vec![])?))
            }
            Some(Found::Accessor { get: None, .. }) => Ok(Some(V::Undef)),
            None => Ok(None),
        }
    }

    /// A plain object with `proto` as its prototype.
    pub(super) fn object_with_proto(&self, proto: Option<V>) -> V {
        let o = Obj::new(Kind::Plain);
        *o.proto.borrow_mut() = proto;
        V::Obj(o)
    }

    pub(super) fn define_data(&mut self, obj: &V, key: &str, v: V, enumerable: bool) {
        let V::Obj(o) = obj else { return };
        Self::note_write(o);
        o.accessors.borrow_mut().retain(|a| &*a.key != key);
        obj.set_own(key, v);
        let mut ne = o.nonenum.borrow_mut();
        if enumerable {
            ne.retain(|k| &**k != key);
        } else if !ne.iter().any(|k| &**k == key) {
            ne.push(Rc::from(key));
        }
    }

    pub(super) fn define_accessor(
        &mut self,
        obj: &V,
        key: &str,
        get: Option<V>,
        set: Option<V>,
        enumerable: bool,
    ) {
        let V::Obj(o) = obj else { return };
        Self::note_write(o);
        o.props.borrow_mut().retain(|(k, _)| &**k != key);
        let mut acc = o.accessors.borrow_mut();
        if let Some(a) = acc.iter_mut().find(|a| &*a.key == key) {
            if get.is_some() {
                a.get = get;
            }
            if set.is_some() {
                a.set = set;
            }
            a.enumerable = enumerable;
        } else {
            acc.push(Accessor {
                key: Rc::from(key),
                get,
                set,
                enumerable,
            });
        }
    }

    /// `obj[key] = v` for an ordinary object: a setter on the chain runs; otherwise the property is written (own),
    /// unless the object is frozen or cannot be extended.
    pub(super) fn set_prop(&mut self, obj: &V, key: &str, v: V) -> R<()> {
        let V::Obj(o) = obj else { return Ok(()) };
        Self::note_write(o);
        if key == "__proto__" {
            super::intrinsics::set_proto_of(o, v);
            return Ok(());
        }
        let own_data = o.props.borrow().iter().any(|(k, _)| &**k == key);
        let flags = o.flags.get();
        if own_data {
            if flags & FROZEN != 0 || o.readonly.borrow().iter().any(|k| &**k == key) {
                if self.strict {
                    return self.type_error(&format!(
                        "Cannot assign to read only property '{key}' of object"
                    ));
                }
                return Ok(());
            }
            obj.set_own(key, v);
            return Ok(());
        }
        if let Some(Found::Accessor { set, .. }) = self.find_prop(obj, key) {
            if let Some(s) = set {
                self.call(&s, obj.clone(), vec![v])?;
            } else if self.strict {
                return self.type_error(&format!(
                    "Cannot set property {key} of #<Object> which has only a getter"
                ));
            }
            return Ok(());
        }
        if flags & (FROZEN | SEALED | NO_EXT) != 0 {
            if self.strict {
                return self.type_error(&format!(
                    "Cannot add property {key}, object is not extensible"
                ));
            }
            return Ok(());
        }
        obj.set_own(key, v);
        Ok(())
    }

    /// The enumerable own entries of `v` in the order `Object.keys` reports them: integer keys ascending, then the rest in
    /// creation order. Accessors are read.
    pub(super) fn enumerable_entries(&mut self, v: &V) -> Vec<(String, V)> {
        let mut out: Vec<(String, V)> = Vec::new();
        if let Some((t, h)) = Self::proxy_parts(v) {
            let keys = self.proxy_keys(&t, &h);
            for k in keys {
                let val = self.get_member(v, &k).unwrap_or(V::Undef);
                out.push((k, val));
            }
            return out;
        }
        if matches!(v.host_kind(), Some(Host::Dataset(_))) {
            // `el.dataset`: one entry per data-* attribute, under its camelCase name
            for k in self.own_keys(v, false) {
                let val = self.get_member(v, &k).unwrap_or(V::Undef);
                out.push((k, val));
            }
            return out;
        }
        if let V::Obj(o) = v {
            if let Kind::Array(a) = &*o.kind.borrow() {
                for (i, x) in a.iter().enumerate() {
                    out.push((i.to_string(), x.clone()));
                }
            }
            if let Kind::Typed(t) = &*o.kind.borrow() {
                for (i, x) in t.items().into_iter().enumerate() {
                    out.push((i.to_string(), x));
                }
            }
            let nonenum: Vec<Rc<str>> = o.nonenum.borrow().clone();
            for (k, x) in o.props.borrow().iter() {
                if is_internal_key(k) || nonenum.iter().any(|n| n == k) {
                    continue;
                }
                out.push((k.to_string(), x.clone()));
            }
            let accessors: Vec<(Rc<str>, Option<V>, bool)> = o
                .accessors
                .borrow()
                .iter()
                .map(|a| (a.key.clone(), a.get.clone(), a.enumerable))
                .collect();
            for (k, g, en) in accessors {
                if !en || is_internal_key(&k) {
                    continue;
                }
                let val = match g {
                    Some(g) => self.call(&g, v.clone(), vec![]).unwrap_or(V::Undef),
                    None => V::Undef,
                };
                out.push((k.to_string(), val));
            }
        } else if let V::Str(s) = v {
            for (i, c) in s.chars().enumerate() {
                out.push((i.to_string(), V::str(&c.to_string())));
            }
        }
        // integer keys first, ascending
        let (mut ints, rest): (Vec<_>, Vec<_>) = out
            .into_iter()
            .partition(|(k, _)| is_index_key(k).is_some());
        ints.sort_by_key(|(k, _)| is_index_key(k).unwrap_or(0));
        // an array's indices were pushed in order already; the stable sort keeps them
        ints.extend(rest);
        ints
    }

    // ───────────────────────────── conversion ─────────────────────────────

    /// `ToPrimitive(v, hint)` with `hint` one of "default", "number", "string": `[Symbol.toPrimitive]`, then
    /// `valueOf`/`toString` in the order the hint asks for, user-defined ones first, then the built-in behaviour.
    pub(super) fn to_primitive(&mut self, v: &V, hint: &str) -> R<V> {
        let V::Obj(o) = v else { return Ok(v.clone()) };
        // `Object(1n)` keeps its BigInt in a hidden slot
        if let Some(p) = v.own("%bigint") {
            return Ok(p);
        }
        // the page's Symbol.toPrimitive, valueOf and toString on a builtin prototype
        if let Some(r) = self.user_to_primitive(v, hint)? {
            return Ok(r);
        }
        // a `URL` is its `href` (`url + ""`, `"" + url`)
        if matches!(v.own("%url"), Some(V::Bool(true))) {
            if let Some(href @ V::Str(_)) = v.own("href") {
                return Ok(href);
            }
        }
        enum Tag {
            Host,
            Symbol,
            Builtin,
            Plain,
        }
        let tag = match &*o.kind.borrow() {
            Kind::Host(_) => Tag::Host,
            Kind::Symbol(..) => Tag::Symbol,
            Kind::Array(_) | Kind::Error | Kind::Func(_) | Kind::Bound(..) | Kind::BoundFn(..) => {
                Tag::Builtin
            }
            _ => Tag::Plain,
        };
        if matches!(tag, Tag::Host | Tag::Symbol) {
            return Ok(v.clone());
        }
        if let Some(Found::Data(f)) = self.find_prop(v, SYM_TO_PRIMITIVE) {
            if f.is_function() {
                let r = self.call(&f, v.clone(), vec![V::str(hint)])?;
                if !matches!(r, V::Obj(_)) {
                    return Ok(r);
                }
                return self.type_error("Cannot convert object to primitive value");
            }
        }
        let is_date = v.own("%date").is_some();
        let string_first = hint == "string" || (hint == "default" && is_date);
        let order: [&str; 2] = if string_first {
            ["toString", "valueOf"]
        } else {
            ["valueOf", "toString"]
        };
        for m in order {
            if let Some(Found::Data(f)) = self.find_prop(v, m) {
                if f.is_function() {
                    let r = self.call(&f, v.clone(), vec![])?;
                    if !matches!(r, V::Obj(_)) {
                        return Ok(r);
                    }
                    continue;
                }
            }
            match (m, &tag) {
                ("valueOf", _) if is_date => return Ok(v.own("%date").unwrap_or(V::Num(f64::NAN))),
                ("valueOf", _) => {}
                ("toString", Tag::Builtin) => return Ok(V::str(&self.to_str(v)?)),
                ("toString", _) if is_date => {
                    let ms = match v.own("%date") {
                        Some(V::Num(n)) => n,
                        _ => f64::NAN,
                    };
                    return Ok(V::str(&Self::date_to_string(ms)));
                }
                ("toString", _) if super::typed_array::typed_view(v).is_some() => {
                    let items = super::typed_array::typed_view(v)
                        .map(|t| t.items())
                        .unwrap_or_default();
                    return Ok(V::str(&self.to_str(&V::array(items))?));
                }
                ("toString", _) if self.chain_proto(v).is_none() && matches!(tag, Tag::Plain) => {
                    return self.type_error("Cannot convert object to primitive value")
                }
                ("toString", _) => return Ok(V::str(&self.object_tag(v))),
                _ => {}
            }
        }
        self.type_error("Cannot convert object to primitive value")
    }

    /// `Proto.method.call(receiver, ...)`: the built-in method of `proto` run on `receiver`.
    pub(super) fn call_proto_method(
        &mut self,
        proto: &V,
        name: &str,
        receiver: V,
        args: Vec<V>,
    ) -> R {
        let Some(Host::Proto(kind)) = proto.host_kind() else {
            return self.type_error("value is not a function");
        };
        // an Array method run on a Proxy of an array (`state.filter(...)`, `Array.prototype.map.call(proxy, ...)`): the
        // elements are read through the proxy (its `get` trap), the method runs on that snapshot, and a method that
        // changes the array writes the difference back through the proxy (its `set` trap, `length` included)
        if kind == "Array"
            && matches!(&receiver, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Proxy(..)))
            && receiver.is_array()
        {
            let len = self.get_member(&receiver, "length")?;
            let n = self.to_num(&len)?.max(0.0) as usize;
            let mut before = Vec::with_capacity(n);
            for i in 0..n {
                before.push(self.get_member(&receiver, &i.to_string())?);
            }
            let snap = V::array(before.clone());
            let out = self.call_proto_method(proto, name, snap.clone(), args)?;
            if matches!(
                name,
                "push"
                    | "pop"
                    | "shift"
                    | "unshift"
                    | "splice"
                    | "sort"
                    | "reverse"
                    | "fill"
                    | "copyWithin"
            ) {
                let after = snap.array_items().unwrap_or_default();
                for (i, v) in after.iter().enumerate() {
                    if before.get(i).is_none_or(|b| !strict_eq(b, v)) {
                        self.set_member(&receiver, &i.to_string(), v.clone())?;
                    }
                }
                if after.len() != before.len() {
                    self.set_member(&receiver, "length", V::Num(after.len() as f64))?;
                }
            }
            return Ok(if strict_eq(&out, &snap) {
                receiver
            } else {
                out
            });
        }
        let receiver = if matches!(kind, "Number" | "String" | "Boolean") {
            Self::unwrap_primitive(&receiver)
        } else {
            receiver
        };
        if let Some(v) = self.proto_native(kind, name, &receiver, &args)? {
            return Ok(v);
        }
        if kind == "Object" && name == "toString" {
            return Ok(V::str(&self.object_tag(&receiver)));
        }
        if kind == "Object" && name == "hasOwnProperty" {
            let k = self.to_prop_key(&arg(&args, 0))?;
            return Ok(V::Bool(self.has_own(&receiver, &k)));
        }
        // array methods work on any array-like receiver
        let receiver =
            if kind == "Array" && !receiver.is_array() && matches!(receiver, V::Obj(_) | V::Str(_))
            {
                let len = match self.get_member(&receiver, "length")? {
                    V::Num(n) if n.is_finite() && n >= 0.0 => self.array_len(n)?,
                    _ => 0,
                };
                let mut items = Vec::with_capacity(len);
                for i in 0..len {
                    items.push(self.get_member(&receiver, &i.to_string())?);
                }
                V::array(items)
            } else {
                receiver
            };
        if let Some(v) = self.builtin_method(&receiver, name, &args)? {
            return Ok(v);
        }
        if receiver.host_kind().is_some() {
            let f = self.get_member(&receiver, name)?;
            if f.is_function() {
                return self.call(&f, receiver, args);
            }
        }
        self.type_error(&format!("{name} is not a function"))
    }

    // ───────────────────────────── symbols ─────────────────────────────

    /// The symbol whose key string is `@@<id>` (a property key coming back to script as a value).
    pub(super) fn symbol_for_key(&mut self, id: &str) -> V {
        let n: u64 = id.parse().unwrap_or(0);
        if let Some((_, v)) = self
            .w()
            .symbols
            .iter()
            .find(|(k, _)| *k == format!("@@{n}"))
        {
            return v.clone();
        }
        for (_, v) in &self.w().symbol_registry {
            if matches!(v, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Symbol(i, _) if *i == n))
            {
                return v.clone();
            }
        }
        V::Obj(Obj::new(Kind::Symbol(n, Rc::from(""))))
    }

    pub(super) fn new_symbol(&mut self, desc: &str) -> V {
        let id = self.w().id() + 100;
        V::Obj(Obj::new(Kind::Symbol(id, Rc::from(desc))))
    }

    /// The well-known symbol with key string `key` (created once per world).
    pub(super) fn well_known(&mut self, key: &str, desc: &str) -> V {
        if let Some((_, v)) = self.w().symbols.iter().find(|(k, _)| k == key) {
            return v.clone();
        }
        let id: u64 = key.trim_start_matches("@@").parse().unwrap_or(0);
        let v = V::Obj(Obj::new(Kind::Symbol(id, Rc::from(desc))));
        self.w().symbols.push((key.to_string(), v.clone()));
        v
    }

    /// The property key of a value used as `obj[value]`.
    pub(super) fn to_prop_key(&mut self, v: &V) -> R<String> {
        if let V::Obj(o) = v {
            let key = if let Kind::Symbol(id, _) = &*o.kind.borrow() {
                Some(format!("@@{id}"))
            } else {
                None
            };
            if let Some(key) = key {
                // remember the symbol by its key, so `getOwnPropertySymbols` can hand it back
                if !self.w().symbols.iter().any(|(k, _)| *k == key) {
                    self.w().symbols.push((key.clone(), v.clone()));
                }
                return Ok(key);
            }
        }
        self.to_str(v)
    }

    pub(super) fn symbol_static(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "iterator" => self.well_known(SYM_ITERATOR, "Symbol.iterator"),
            "asyncIterator" => self.well_known(SYM_ASYNC_ITERATOR, "Symbol.asyncIterator"),
            "toPrimitive" => self.well_known(SYM_TO_PRIMITIVE, "Symbol.toPrimitive"),
            "toStringTag" => self.well_known(SYM_TO_STRING_TAG, "Symbol.toStringTag"),
            "hasInstance" => self.well_known(SYM_HAS_INSTANCE, "Symbol.hasInstance"),
            "species" | "isConcatSpreadable" | "unscopables" | "match" | "replace" | "search"
            | "split" => {
                let k = format!("@@{}", 10 + name.len());
                self.well_known(&k, &format!("Symbol.{name}"))
            }
            "for" => {
                let key = self.to_str(&arg(args, 0))?;
                if let Some((_, v)) = self.w().symbol_registry.iter().find(|(k, _)| *k == key) {
                    return Ok(Some(v.clone()));
                }
                let s = self.new_symbol(&key);
                self.w().symbol_registry.push((key, s.clone()));
                s
            }
            "keyFor" => {
                let s = arg(args, 0);
                let found = self
                    .w()
                    .symbol_registry
                    .iter()
                    .find(|(_, v)| strict_eq(v, &s))
                    .map(|(k, _)| k.clone());
                found.map_or(V::Undef, |k| V::str(&k))
            }
            _ => return Ok(None),
        }))
    }

    // ───────────────────────────── iteration ─────────────────────────────

    /// Values of an iterable object that implements `[Symbol.iterator]`.
    pub(super) fn iterate_protocol(&mut self, v: &V) -> R<Vec<V>> {
        let f = match self.find_prop(v, SYM_ITERATOR) {
            Some(Found::Data(f)) if f.is_function() => f,
            Some(Found::Accessor { get: Some(g), .. }) => self.call(&g, v.clone(), vec![])?,
            _ => return self.type_error("value is not iterable"),
        };
        let it = self.call(&f, v.clone(), vec![])?;
        let mut out = Vec::new();
        for _ in 0..5_000_000 {
            let r = self.call_method(&it, "next", vec![])?;
            if self.get_member(&r, "done")?.truthy() {
                return Ok(out);
            }
            out.push(self.get_member(&r, "value")?);
            self.array_len(out.len() as f64)?;
        }
        throw(self, "RangeError", "iterator did not finish")
    }

    // ───────────────────────────── constructors and classes ─────────────────────────────

    pub(super) fn class_info(f: &V) -> Option<Rc<ClassInfo>> {
        match f {
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Func(c) => c.class.clone(),
                _ => None,
            },
            _ => None,
        }
    }

    fn closure_parts(f: &V) -> Option<(Rc<FuncDef>, ScopeRef)> {
        match f {
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Func(c) => Some((c.def.clone(), c.scope.clone())),
                _ => None,
            },
            _ => None,
        }
    }

    /// `F.prototype` of a user function, created on first use.
    pub(super) fn function_prototype(&mut self, f: &V) -> Option<V> {
        let V::Obj(o) = f else { return None };
        if let Some(p) = o
            .props
            .borrow()
            .iter()
            .find(|(k, _)| &**k == "prototype")
            .map(|(_, v)| v.clone())
        {
            return Some(p);
        }
        let ctor_like = matches!(&*o.kind.borrow(), Kind::Func(c) if !c.def.arrow && !c.def.no_ctor && !(c.def.is_async && !c.def.generator));
        if !ctor_like {
            return None;
        }
        let proto = self.object_with_proto(None);
        self.define_data(&proto, "constructor", f.clone(), false);
        self.define_data(f, "prototype", proto.clone(), false);
        Some(proto)
    }

    /// Run the field initialisers of class `cls` on `this`.
    pub(super) fn init_fields(&mut self, cls: &V, this: &V) -> R<()> {
        let Some(info) = Self::class_info(cls) else {
            return Ok(());
        };
        let fields: Vec<(Rc<str>, Option<Expr>)> = info
            .fields
            .borrow()
            .iter()
            .map(|f| (f.key.clone(), f.init.clone()))
            .collect();
        for (key, init) in fields {
            let scope = Scope::new(Some(info.scope.clone()));
            scope.declare("this", this.clone());
            let v = match init {
                Some(e) => self.eval(&e, &scope)?,
                None => V::Undef,
            };
            self.define_data(this, &key, v, true);
        }
        Ok(())
    }

    /// Run constructor `f` on `this` (a base class or plain function initialises its fields first; a derived class does
    /// it when its `super()` returns).
    pub(super) fn run_ctor(&mut self, f: &V, this: &V, args: Vec<V>) -> R {
        let Some((def, scope)) = Self::closure_parts(f) else {
            return self.type_error("value is not a constructor");
        };
        let derived = Self::class_info(f).is_some_and(|i| i.parent.is_some());
        if !derived {
            self.init_fields(f, this)?;
        }
        self.call_closure_pub(&def, &scope, (f, this.clone()), args)
    }

    /// `new f(...args)` for a function or class written in the page.
    pub(super) fn construct_user(&mut self, f: &V, args: Vec<V>) -> R {
        let Some((def, _)) = Self::closure_parts(f) else {
            return self.type_error("value is not a constructor");
        };
        if def.arrow
            || def.generator
            || def.is_async
            || (def.no_ctor && Self::class_info(f).is_none())
        {
            return self.type_error("value is not a constructor");
        }
        let proto = self.function_prototype(f);
        let this = self.object_with_proto(proto);
        let r = self.run_ctor(f, &this, args)?;
        Ok(if matches!(r, V::Obj(_)) { r } else { this })
    }

    /// `super(...)` in a derived constructor: the parent initialises `this`, then this class's fields run.
    pub(super) fn super_call(&mut self, scope: &ScopeRef, args: Vec<V>) -> R {
        let cls = scope.lookup("%class").unwrap_or(V::Undef);
        let this = scope.lookup("this").unwrap_or(V::Undef);
        let parent = self.proto_of(&cls);
        match parent {
            Some(p) if matches!(self.closure_kind(&p), ClosureKind::User) => {
                self.run_ctor(&p, &this, args)?;
            }
            Some(p) if p.is_function() && matches!(this.host_kind(), Some(Host::Element(_))) => {
                // a custom element being upgraded: the element already exists
            }
            Some(p) if p.is_function() => {
                // a built-in parent (Error, Map, Array, ...): build it, then make `this` that object
                let built = self.construct(&p, args)?;
                self.graft(&this, &built);
            }
            _ => {}
        }
        self.init_fields(&cls, &this)?;
        Ok(V::Undef)
    }

    fn closure_kind(&self, f: &V) -> ClosureKind {
        match f {
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Func(_) => ClosureKind::User,
                _ => ClosureKind::Other,
            },
            _ => ClosureKind::Other,
        }
    }

    /// Make `target` (an object being constructed) the object `built` is: its kind and own properties.
    fn graft(&mut self, target: &V, built: &V) {
        let (V::Obj(t), V::Obj(b)) = (target, built) else {
            return;
        };
        if Rc::ptr_eq(t, b) {
            return;
        }
        let kind = std::mem::replace(&mut *b.kind.borrow_mut(), Kind::Plain);
        *t.kind.borrow_mut() = kind;
        let props: Vec<(Rc<str>, V)> = b.props.borrow().clone();
        for (k, v) in props {
            target.set_own(&k, v);
        }
    }

    /// Evaluate a class definition to its constructor function.
    pub(super) fn eval_class(&mut self, def: &Rc<ClassDef>, scope: &ScopeRef) -> R {
        let class_scope = Scope::new(Some(scope.clone()));
        let parent = match &def.parent {
            Some(e) => Some(self.eval(e, scope)?),
            None => None,
        };
        let proto_parent = match &parent {
            Some(p) if matches!(p, V::Null) => None,
            Some(p) => {
                if !p.is_function() {
                    return self.type_error("Class extends value is not a constructor or null");
                }
                match self.get_member(p, "prototype")? {
                    v @ V::Obj(_) => Some(v),
                    _ => None,
                }
            }
            None => None,
        };
        let info = Rc::new(ClassInfo {
            parent: parent.clone().filter(|p| !matches!(p, V::Null)),
            fields: std::cell::RefCell::new(Vec::new()),
            scope: class_scope.clone(),
        });
        let ctor_def = match &def.ctor {
            Some(c) => c.clone(),
            None => {
                let src = if info.parent.is_some() {
                    "(function(...args){ super(...args); })"
                } else {
                    "(function(){})"
                };
                match super::parse::parse_expression(src) {
                    Ok(Expr::Func(f)) => f,
                    _ => return Err(Ctl::Unsupported("default constructor".into())),
                }
            }
        };
        let proto = self.object_with_proto(proto_parent);
        let f = V::Obj(Obj::new(Kind::Func(Closure {
            def: ctor_def,
            scope: class_scope.clone(),
            this: V::Undef,
            home: Some(proto.clone()),
            class: Some(info.clone()),
        })));
        self.define_data(&f, "prototype", proto.clone(), false);
        self.define_data(&proto, "constructor", f.clone(), false);
        if let Some(p) = &info.parent {
            if let V::Obj(fo) = &f {
                *fo.proto.borrow_mut() = Some(p.clone());
            }
        }
        // Function.prototype.toString of a class is the class's own source text
        if let V::Obj(fo) = &f {
            fo.props
                .borrow_mut()
                .push((Rc::from("%src"), V::str(&def.source)));
        }
        if let Some(n) = &def.name {
            super::intrinsics::name_function(&f, n);
            class_scope.declare(n, f.clone());
        }
        for m in &def.members {
            let target = if m.is_static {
                f.clone()
            } else {
                proto.clone()
            };
            let key = match &m.key {
                PropKey::Name(n) => n.to_string(),
                PropKey::Computed(e) => {
                    let kv = self.eval(e, &class_scope)?;
                    self.to_prop_key(&kv)?
                }
            };
            match &m.kind {
                MemberKind::Method(d) => {
                    let mf = self.make_method(d.clone(), &class_scope, &target);
                    super::intrinsics::name_function(&mf, &key);
                    self.define_data(&target, &key, mf, false);
                }
                MemberKind::Getter(d) => {
                    let g = self.make_method(d.clone(), &class_scope, &target);
                    super::intrinsics::name_function(&g, &format!("get {key}"));
                    self.define_accessor(&target, &key, Some(g), None, false);
                }
                MemberKind::Setter(d) => {
                    let s = self.make_method(d.clone(), &class_scope, &target);
                    super::intrinsics::name_function(&s, &format!("set {key}"));
                    self.define_accessor(&target, &key, None, Some(s), false);
                }
                MemberKind::Field(init) => {
                    if m.is_static {
                        let fs = Scope::new(Some(class_scope.clone()));
                        fs.declare("this", f.clone());
                        let v = match init {
                            Some(e) => self.eval(e, &fs)?,
                            None => V::Undef,
                        };
                        self.define_data(&f, &key, v, true);
                    } else {
                        info.fields.borrow_mut().push(FieldDef {
                            key: Rc::from(key.as_str()),
                            init: init.clone(),
                        });
                    }
                }
                MemberKind::StaticBlock(body) => {
                    let bs = Scope::new(Some(class_scope.clone()));
                    bs.declare("this", f.clone());
                    self.exec_block(body, &bs)?;
                }
            }
        }
        Ok(f)
    }

    /// A method closure whose `super` looks in the prototype of `home`.
    pub(super) fn make_method(&self, def: Rc<FuncDef>, scope: &ScopeRef, home: &V) -> V {
        V::Obj(Obj::new(Kind::Func(Closure {
            def,
            scope: scope.clone(),
            this: V::Undef,
            home: Some(home.clone()),
            class: None,
        })))
    }

    /// `super.key` (a read; a call passes `this` on).
    pub(super) fn super_get(&mut self, scope: &ScopeRef, key: &str) -> R {
        let home = scope.lookup("%home").unwrap_or(V::Undef);
        let this = scope.lookup("this").unwrap_or(V::Undef);
        let Some(parent) = self.proto_of(&home) else {
            return Ok(V::Undef);
        };
        Ok(self.get_chain(&parent, key, &this)?.unwrap_or(V::Undef))
    }

    // ───────────────────────────── instanceof ─────────────────────────────

    /// Is `a` an instance of the user function or class `b`?
    pub(super) fn instance_of_user(&mut self, a: &V, b: &V) -> R<bool> {
        let target = match b {
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::BoundFn(t, ..) => Some(t.clone()),
                _ => None,
            },
            _ => None,
        };
        if let Some(t) = target {
            return self.instance_of_user(a, &t);
        }
        let proto = self.get_member(b, "prototype")?;
        if let Some(Host::Element(i)) = a.host_kind() {
            if let Some(class) = self.get_expando(&super::world::Tgt::Element(i), "%ce_class") {
                let mut cur = Some(self.get_member(&class, "prototype")?);
                for _ in 0..MAX_CHAIN {
                    let Some(c) = cur else { return Ok(false) };
                    if strict_eq(&c, &proto) {
                        return Ok(true);
                    }
                    cur = self.proto_of(&c);
                }
                return Ok(false);
            }
        }
        let mut cur = self.chain_proto(a);
        for _ in 0..MAX_CHAIN {
            let Some(c) = cur else { return Ok(false) };
            if strict_eq(&c, &proto) {
                return Ok(true);
            }
            cur = self.chain_proto(&c);
        }
        Ok(false)
    }

    /// Does `v`'s prototype chain pass through the built-in prototype `name` (a class that extends `Error`, ...)?
    pub(super) fn chain_has_builtin(&mut self, v: &V, name: &str) -> bool {
        let mut cur = self.chain_proto(v);
        for _ in 0..MAX_CHAIN {
            let Some(c) = cur else { return false };
            if matches!(c.host_kind(), Some(Host::Proto(n)) if n == name) {
                return true;
            }
            cur = self.chain_proto(&c);
        }
        false
    }

    // ───────────────────────────── Object statics ─────────────────────────────

    pub(super) fn property_descriptor(&mut self, obj: &V, key: &str) -> R {
        let V::Obj(o) = obj else { return Ok(V::Undef) };
        // the accessors of the DOM interfaces (`Object.getOwnPropertyDescriptor(Node.prototype, "firstChild").get`):
        // frameworks (Svelte) fetch them once and call them on nodes
        if matches!(
            obj.host_kind(),
            Some(Host::Proto(
                "Node"
                    | "Element"
                    | "HTMLElement"
                    | "CharacterData"
                    | "Text"
                    | "Document"
                    | "DocumentFragment"
                    | "EventTarget"
            ))
        ) && DOM_ACCESSORS.contains(&key)
        {
            let make = self.eval_source(
                "(k) => ({ get: function () { return this[k]; }, set: function (v) { this[k] = v; }, enumerable: true, configurable: true })",
            )?;
            return self.call(&make, V::Undef, vec![V::str(key)]);
        }
        // typed-array constructors and prototypes: BYTES_PER_ELEMENT is fixed; the Array and String prototypes' length
        if key == "BYTES_PER_ELEMENT"
            && matches!(obj.host_kind(), Some(Host::Global(g) | Host::Proto(g)) if super::intrinsics::TYPED_NAMES.contains(&g))
        {
            let v = self.get_member(obj, key)?;
            return Ok(V::object(vec![
                ("value", v),
                ("writable", V::Bool(false)),
                ("enumerable", V::Bool(false)),
                ("configurable", V::Bool(false)),
            ]));
        }
        if key == "length" && matches!(obj.host_kind(), Some(Host::Proto("Array" | "String"))) {
            let v = self.get_member(obj, key)?;
            return Ok(V::object(vec![
                ("value", v),
                ("writable", V::Bool(true)),
                ("enumerable", V::Bool(false)),
                ("configurable", V::Bool(false)),
            ]));
        }
        // a function's own `name` and `length`: not writable or enumerable, configurable
        if matches!(key, "name" | "length")
            && obj.is_function()
            && !o.props.borrow().iter().any(|(k, _)| &**k == key)
        {
            let v = self.get_member(obj, key)?;
            return Ok(V::object(vec![
                ("value", v),
                ("writable", V::Bool(false)),
                ("enumerable", V::Bool(false)),
                ("configurable", V::Bool(true)),
            ]));
        }
        if let Some(view) = super::typed_array::typed_view(obj) {
            return Ok(match super::typed_array::canonical_index(key) {
                Some(Some(i)) => match view.get(i) {
                    Some(v) => V::object(vec![
                        ("value", v),
                        ("writable", V::Bool(true)),
                        ("enumerable", V::Bool(true)),
                        ("configurable", V::Bool(true)),
                    ]),
                    None => V::Undef,
                },
                _ => V::Undef,
            });
        }
        let enumerable = !o.nonenum.borrow().iter().any(|k| &**k == key);
        let frozen = o.flags.get() & FROZEN != 0;
        if let Some(v) = o
            .props
            .borrow()
            .iter()
            .find(|(k, _)| &**k == key)
            .map(|(_, v)| v.clone())
        {
            let readonly = o.readonly.borrow().iter().any(|k| &**k == key);
            return Ok(V::object(vec![
                ("value", v),
                ("writable", V::Bool(!frozen && !readonly)),
                ("enumerable", V::Bool(enumerable)),
                (
                    "configurable",
                    V::Bool(
                        o.flags.get() & (FROZEN | SEALED) == 0
                            && !o.nonconfig.borrow().iter().any(|k| &**k == key),
                    ),
                ),
            ]));
        }
        let acc = o
            .accessors
            .borrow()
            .iter()
            .find(|a| &*a.key == key)
            .map(|a| (a.get.clone(), a.set.clone(), a.enumerable));
        if let Some((g, s, en)) = acc {
            return Ok(V::object(vec![
                ("get", g.unwrap_or(V::Undef)),
                ("set", s.unwrap_or(V::Undef)),
                ("enumerable", V::Bool(en)),
                ("configurable", V::Bool(true)),
            ]));
        }
        if let Kind::Array(a) = &*o.kind.borrow() {
            if let Ok(i) = key.parse::<usize>() {
                if let Some(v) = a.get(i) {
                    return Ok(V::object(vec![
                        ("value", v.clone()),
                        ("writable", V::Bool(true)),
                        ("enumerable", V::Bool(true)),
                        ("configurable", V::Bool(true)),
                    ]));
                }
            }
            if key == "length" {
                return Ok(V::object(vec![
                    ("value", V::Num(a.len() as f64)),
                    ("writable", V::Bool(true)),
                    ("enumerable", V::Bool(false)),
                    ("configurable", V::Bool(false)),
                ]));
            }
        }
        Ok(V::Undef)
    }

    pub(super) fn define_property(&mut self, obj: &V, key: &str, desc: &V) -> R<()> {
        if !matches!(obj, V::Obj(_)) {
            return self.type_error("Object.defineProperty called on non-object");
        }
        if let Some(view) = super::typed_array::typed_view(obj) {
            // an index outside the array cannot be defined (Reflect.defineProperty reports it as false)
            let out = match super::typed_array::canonical_index(key) {
                Some(Some(i)) => i >= view.length(),
                Some(None) => true,
                None => false,
            };
            if out {
                return self.type_error("Invalid typed array index");
            }
            if let Some(v) = desc.own("value") {
                self.typed_store(&view, key, &v)?;
            }
            return Ok(());
        }
        let get = desc.own("get").filter(V::is_function);
        let set = desc.own("set").filter(V::is_function);
        let flag = |d: &V, k: &str, default: bool| d.own(k).map_or(default, |v| v.truthy());
        let existed = self.has_own(obj, key);
        let enumerable = flag(desc, "enumerable", false);
        if get.is_some() || set.is_some() {
            self.define_accessor(obj, key, get, set, enumerable);
            return Ok(());
        }
        if let Some(v) = desc.own("value") {
            if let V::Obj(o) = obj {
                if o.flags.get() & FROZEN != 0 && existed {
                    return self.type_error(&format!("Cannot redefine property: {key}"));
                }
            }
            let enumerable = if existed && desc.own("enumerable").is_none() {
                !matches!(obj, V::Obj(o) if o.nonenum.borrow().iter().any(|k| &**k == key))
            } else {
                enumerable
            };
            self.define_data(obj, key, v, enumerable);
            if let V::Obj(o) = obj {
                let readonly = o.readonly.borrow().iter().any(|k| &**k == key);
                let writable = match desc.own("writable") {
                    Some(w) => w.truthy(),
                    None => existed && !readonly,
                };
                let nonconfig = o.nonconfig.borrow().iter().any(|k| &**k == key);
                let configurable = match desc.own("configurable") {
                    Some(c) => c.truthy(),
                    None => existed && !nonconfig,
                };
                let mut nc = o.nonconfig.borrow_mut();
                nc.retain(|k| &**k != key);
                if !configurable {
                    nc.push(Rc::from(key));
                }
                drop(nc);
                let mut ro = o.readonly.borrow_mut();
                ro.retain(|k| &**k != key);
                if !writable {
                    ro.push(Rc::from(key));
                }
            }
        } else if existed {
            // only attributes change
            if let (V::Obj(o), Some(en)) = (obj, desc.own("enumerable")) {
                let mut ne = o.nonenum.borrow_mut();
                ne.retain(|k| &**k != key);
                if !en.truthy() {
                    ne.push(Rc::from(key));
                }
            }
        } else {
            self.define_data(obj, key, V::Undef, enumerable);
        }
        Ok(())
    }

    pub(super) fn has_own(&self, obj: &V, key: &str) -> bool {
        match obj {
            V::Obj(o) => {
                o.props.borrow().iter().any(|(k, _)| &**k == key)
                    || (matches!(key, "name" | "length")
                        && matches!(&*o.kind.borrow(), Kind::Host(Host::Proto("Function"))))
                    || o.accessors.borrow().iter().any(|a| &*a.key == key)
                    || match &*o.kind.borrow() {
                        Kind::Array(a) => {
                            key == "length" || key.parse::<usize>().is_ok_and(|i| i < a.len())
                        }
                        Kind::Typed(t) => key.parse::<usize>().is_ok_and(|i| i < t.length()),
                        _ => false,
                    }
            }
            V::Str(s) => {
                key == "length" || key.parse::<usize>().is_ok_and(|i| i < s.chars().count())
            }
            _ => false,
        }
    }

    pub(super) fn object_static(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        Ok(Some(match name {
            "create" => {
                let proto = if matches!(a0, V::Obj(_)) {
                    Some(a0.clone())
                } else {
                    None
                };
                let o = self.object_with_proto(proto);
                if let (V::Obj(ob), V::Null) = (&o, &a0) {
                    ob.flags.set(ob.flags.get() | super::intrinsics::NULL_PROTO);
                }
                if let Some(props) = args.get(1).filter(|p| matches!(p, V::Obj(_))) {
                    for (k, d) in self.enumerable_entries(props) {
                        self.define_property(&o, &k, &d)?;
                    }
                }
                o
            }
            "getPrototypeOf" => match &a0 {
                V::Undef | V::Null => {
                    return self
                        .type_error("Cannot convert undefined or null to object")
                        .map(Some)
                }
                V::Obj(_) => self.chain_proto(&a0).unwrap_or(V::Null),
                prim => self.primitive_proto(prim).unwrap_or(V::Null),
            },
            "setPrototypeOf" => {
                if let V::Obj(o) = &a0 {
                    let p = arg(args, 1);
                    super::intrinsics::set_proto_of(o, p);
                }
                a0
            }
            "defineProperty" => {
                let k = self.to_prop_key(&arg(args, 1))?;
                self.define_property(&a0, &k, &arg(args, 2))?;
                a0
            }
            "defineProperties" => {
                for (k, d) in self.enumerable_entries(&arg(args, 1)) {
                    self.define_property(&a0, &k, &d)?;
                }
                a0
            }
            "getOwnPropertyDescriptor" => {
                let k = self.to_prop_key(&arg(args, 1))?;
                self.property_descriptor(&a0, &k)?
            }
            "getOwnPropertyDescriptors" => {
                let out = V::object(vec![]);
                for k in self.own_keys(&a0, true) {
                    let d = self.property_descriptor(&a0, &k)?;
                    out.set_own(&k, d);
                }
                out
            }
            "getOwnPropertyNames" => V::array(
                self.own_keys(&a0, true)
                    .into_iter()
                    .filter(|k| !is_symbol_key(k))
                    .map(|k| V::str(&k))
                    .collect(),
            ),
            "getOwnPropertySymbols" => V::array(self.own_symbols(&a0)),
            "keys" => V::array(
                self.enumerable_entries(&a0)
                    .into_iter()
                    .map(|(k, _)| V::str(&k))
                    .collect(),
            ),
            "values" => V::array(
                self.enumerable_entries(&a0)
                    .into_iter()
                    .map(|(_, v)| v)
                    .collect(),
            ),
            "entries" => V::array(
                self.enumerable_entries(&a0)
                    .into_iter()
                    .map(|(k, v)| V::array(vec![V::str(&k), v]))
                    .collect(),
            ),
            "freeze" | "seal" | "preventExtensions" => {
                if name == "freeze"
                    && super::typed_array::typed_view(&a0).is_some_and(|v| v.length() > 0)
                {
                    return self.type_error("Cannot freeze array buffer views with elements");
                }
                if let V::Obj(o) = &a0 {
                    let bit = match name {
                        "freeze" => FROZEN | SEALED | NO_EXT,
                        "seal" => SEALED | NO_EXT,
                        _ => NO_EXT,
                    };
                    o.flags.set(o.flags.get() | bit);
                }
                a0
            }
            "isFrozen" => V::Bool(match &a0 {
                V::Obj(o) => o.flags.get() & FROZEN != 0,
                _ => true,
            }),
            "isSealed" => V::Bool(match &a0 {
                V::Obj(o) => o.flags.get() & SEALED != 0,
                _ => true,
            }),
            "isExtensible" => V::Bool(match &a0 {
                V::Obj(o) => o.flags.get() & NO_EXT == 0,
                _ => false,
            }),
            "is" => {
                let b = arg(args, 1);
                V::Bool(match (&a0, &b) {
                    (V::Num(x), V::Num(y)) => {
                        (x.is_nan() && y.is_nan())
                            || (x == y && x.is_sign_negative() == y.is_sign_negative())
                    }
                    _ => strict_eq(&a0, &b),
                })
            }
            "hasOwn" => {
                let k = self.to_prop_key(&arg(args, 1))?;
                V::Bool(self.has_own(&a0, &k))
            }
            "assign" => {
                for src in args.iter().skip(1) {
                    for (k, v) in self.enumerable_entries(src) {
                        self.set_member(&a0, &k, v)?;
                    }
                }
                a0
            }
            "fromEntries" => {
                let out = V::object(vec![]);
                for pair in self.iterate(&a0)? {
                    let kv = self.iterate(&pair)?;
                    let k = self.to_prop_key(&arg(&kv, 0))?;
                    out.set_own(&k, arg(&kv, 1));
                }
                out
            }
            _ => return Ok(None),
        }))
    }

    /// The symbols that are own property keys of `v` (symbol keys are internal to `own_keys`: read the property table).
    pub(super) fn own_symbols(&mut self, v: &V) -> Vec<V> {
        let mut keys: Vec<String> = match v {
            V::Obj(o) => o
                .props
                .borrow()
                .iter()
                .filter(|(k, _)| is_symbol_key(k))
                .map(|(k, _)| k.to_string())
                .collect(),
            _ => vec![],
        };
        let mut out: Vec<V> = keys
            .drain(..)
            .map(|k| self.symbol_for_key(&k["@@".len()..]))
            .collect();
        // `%TypedArray%[Symbol.species]`, a getter returning `this`
        if matches!(v.host_kind(), Some(Host::Global("TypedArray"))) {
            if let Ok(Some(s)) = self.symbol_static("species", &[]) {
                out.push(s);
            }
        }
        out
    }

    /// Own property keys of `obj` (all of them when `all`, else the enumerable ones).
    pub(super) fn own_keys(&mut self, obj: &V, all: bool) -> Vec<String> {
        let mut keys: Vec<String> = Vec::new();
        if let Some((t, h)) = Self::proxy_parts(obj) {
            return self.proxy_keys(&t, &h);
        }
        if let V::Obj(o) = obj {
            let hk = if let Kind::Host(h) = &*o.kind.borrow() {
                Some(h.clone())
            } else {
                None
            };
            if all {
                match &hk {
                    Some(Host::Global(g)) => {
                        keys.extend(super::protos::statics_of(g).iter().map(|s| s.to_string()))
                    }
                    Some(Host::Proto(_)) => {
                        keys.extend(o.accessors.borrow().iter().map(|a| a.key.to_string()))
                    }
                    _ => {}
                }
            }
            match hk {
                Some(Host::Dataset(i)) => {
                    let attrs: Vec<String> = self
                        .with_doc(|d| {
                            d.elements
                                .get(i)
                                .map(|e| e.attrs().map(|(k, _)| k.to_string()).collect())
                                .unwrap_or_default()
                        })
                        .unwrap_or_default();
                    keys.extend(attrs.iter().filter_map(|a| super::host::dataset_key(a)));
                }
                Some(Host::Storage(local)) => {
                    let page = self.env.page;
                    keys.extend(
                        self.engine
                            .storage_items(page, local)
                            .into_iter()
                            .map(|(k, _)| k),
                    );
                }
                _ => {}
            }
            if let Kind::Array(a) = &*o.kind.borrow() {
                keys.extend((0..a.len()).map(|i| i.to_string()));
                if all {
                    keys.push("length".into());
                }
            }
            // a typed array's indexes are its own keys (its `length` is an accessor on the prototype)
            if let Kind::Typed(t) = &*o.kind.borrow() {
                keys.extend((0..t.length()).map(|i| i.to_string()));
            }
            let nonenum: Vec<Rc<str>> = o.nonenum.borrow().clone();
            for (k, _) in o.props.borrow().iter() {
                if is_internal_key(k) {
                    continue;
                }
                if all || !nonenum.iter().any(|n| n == k) {
                    keys.push(k.to_string());
                }
            }
            for a in o.accessors.borrow().iter() {
                if all || a.enumerable {
                    keys.push(a.key.to_string());
                }
            }
        } else if let V::Str(s) = obj {
            keys.extend((0..s.chars().count()).map(|i| i.to_string()));
            if all {
                keys.push("length".into());
            }
        }
        let (mut ints, rest): (Vec<_>, Vec<_>) =
            keys.into_iter().partition(|k| is_index_key(k).is_some());
        ints.sort_by_key(|k| is_index_key(k).unwrap_or(0));
        ints.extend(rest);
        ints
    }

    /// `Object.prototype.toString.call(v)`.
    pub(super) fn object_tag(&mut self, v: &V) -> String {
        match v {
            V::Undef => "[object Undefined]".into(),
            V::Null => "[object Null]".into(),
            V::Num(_) => "[object Number]".into(),
            V::Str(_) => "[object String]".into(),
            V::Bool(_) => "[object Boolean]".into(),
            V::BigInt(_) => "[object BigInt]".into(),
            V::Obj(_) if v.own("%bigint").is_some() => "[object BigInt]".into(),
            // a typed array's tag is its constructor's name; a buffer or DataView is tagged by its own name
            V::Obj(o) if super::array_buffer::byte_tag(o).is_some() => format!(
                "[object {}]",
                super::array_buffer::byte_tag(o).unwrap_or("Object")
            ),
            V::Obj(o) => {
                if let Some(Found::Data(V::Str(t))) = self.find_prop(v, SYM_TO_STRING_TAG) {
                    return format!("[object {t}]");
                }
                let wtag = super::intrinsics::wrapped(o).map(|p| match p {
                    V::Num(_) => "Number",
                    V::Str(_) => "String",
                    _ => "Boolean",
                });
                let tag = match &*o.kind.borrow() {
                    _ if wtag.is_some() => wtag.unwrap_or("Object"),
                    Kind::Host(Host::Proto(
                        g @ ("Array" | "Function" | "Number" | "String" | "Boolean"),
                    )) => g,
                    Kind::Host(Host::Global(g @ ("Math" | "JSON"))) => g,
                    Kind::Array(_) => "Array",
                    Kind::Func(f) if f.def.generator && f.def.is_async => "AsyncGeneratorFunction",
                    Kind::Func(f) if f.def.generator => "GeneratorFunction",
                    Kind::Func(f) if f.def.is_async => "AsyncFunction",
                    Kind::Func(_) | Kind::Bound(..) | Kind::BoundFn(..) => "Function",
                    Kind::Error => "Error",
                    Kind::Regex(..) => "RegExp",
                    Kind::Set(_) => "Set",
                    Kind::Map(_) => "Map",
                    Kind::Promise(_) => "Promise",
                    Kind::Symbol(..) => "Symbol",
                    Kind::Host(Host::Window) => "Window",
                    Kind::Host(Host::Document) => "HTMLDocument",
                    Kind::Host(Host::Element(_)) => "HTMLElement",
                    _ => "Object",
                };
                if tag == "Object" && (v.own("%date").is_some()) {
                    return "[object Date]".into();
                }
                // generators and array iterators carry their tag
                if tag == "Object" {
                    if let Some(V::Str(t)) = v.own("%tag") {
                        return format!("[object {t}]");
                    }
                }
                format!("[object {tag}]")
            }
        }
    }
}

enum ClosureKind {
    User,
    Other,
}

impl Interp<'_> {
    pub(super) fn proxy_parts(v: &V) -> Option<(V, V)> {
        match v {
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Proxy(t, h) => Some((t.clone(), h.clone())),
                _ => None,
            },
            _ => None,
        }
    }

    /// The keys of a proxy: its `ownKeys` trap, or its target's own enumerable keys.
    fn proxy_keys(&mut self, target: &V, handler: &V) -> Vec<String> {
        if let Ok(trap) = self.get_member(handler, "ownKeys") {
            if trap.is_function() {
                if let Ok(list) = self.call(&trap, handler.clone(), vec![target.clone()]) {
                    return self
                        .iterate(&list)
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|k| {
                            if let V::Str(s) = k {
                                Some(s.to_string())
                            } else {
                                None
                            }
                        })
                        .collect();
                }
            }
        }
        self.enumerable_entries(target)
            .into_iter()
            .map(|(k, _)| k)
            .collect()
    }
}

impl Interp<'_> {
    /// Own properties a host object carries: what the page put on it.
    pub(super) fn host_has_own(&mut self, v: &V, key: &str) -> bool {
        let tgt = match v.host_kind() {
            Some(Host::Element(i)) => super::world::Tgt::Element(i),
            Some(Host::Document) => super::world::Tgt::Document,
            Some(Host::Window) => {
                return self.global.snapshot().iter().any(|(k, _)| &**k == key);
            }
            _ => return false,
        };
        self.get_expando(&tgt, key).is_some()
    }
}

/// Properties of the DOM interfaces that are accessors on their prototypes.
const DOM_ACCESSORS: &[&str] = &[
    "firstChild",
    "lastChild",
    "nextSibling",
    "previousSibling",
    "parentNode",
    "parentElement",
    "childNodes",
    "firstElementChild",
    "lastElementChild",
    "nextElementSibling",
    "previousElementSibling",
    "children",
    "childElementCount",
    "textContent",
    "nodeValue",
    "nodeType",
    "nodeName",
    "isConnected",
    "ownerDocument",
    "innerHTML",
    "outerHTML",
    "className",
    "id",
    "classList",
    "style",
    "attributes",
    "data",
    "innerText",
    "tagName",
    "localName",
    "namespaceURI",
    "baseURI",
];
