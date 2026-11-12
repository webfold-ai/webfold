//! The realm's builtin intrinsics: each builtin constructor and each `X.prototype` is one object,
//! created on first use and shared, so `X.prototype === Object.getPrototypeOf(x)` and
//! `X.prototype.constructor === X` hold. A prototype's own properties are its native methods
//! (`Kind::Bound` on the prototype, dispatched by `call_proto_method`) plus anything the page
//! assigned or defined; its `[[Prototype]]` is its parent intrinsic (`Object.prototype` at the root).
//!
//! An instance without an explicit `[[Prototype]]` inherits from the intrinsic of its kind
//! (`chain_proto`). A prototype the page has written to carries `DIRTY`; a call on a value whose chain
//! has no dirty prototype takes the native fast path (`builtin_method`), so ordinary calls are unchanged.

use super::eval::*;
use super::objects::Found;
use super::value::*;
use std::rc::Rc;

/// The builtin error types with prototypes of their own (`TypeError.prototype`, ...).
const ERROR_NAMES: &[&str] = &[
    "TypeError",
    "RangeError",
    "SyntaxError",
    "ReferenceError",
    "EvalError",
    "URIError",
    "AggregateError",
];

/// A `WeakMap` or `WeakSet`: the collection kind, marked so that it inherits its own prototype.
pub(super) fn weak(kind: Kind) -> V {
    let o = Obj::new(kind);
    o.props
        .borrow_mut()
        .push((Rc::from("%weak"), V::Bool(true)));
    o.nonenum.borrow_mut().push(Rc::from("%weak"));
    V::Obj(o)
}

/// `Object.create(null)` and the like: no `[[Prototype]]`, not even the intrinsic one.
pub(super) const NULL_PROTO: u8 = 16;
/// An intrinsic prototype the page has written to (a property set, defined or deleted on it).
pub(super) const DIRTY: u8 = 32;

pub(super) const TYPED_NAMES: &[&str] = &[
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "BigInt64Array",
    "BigUint64Array",
];

/// The parent of the intrinsic prototype `g` in the `[[Prototype]]` chain (`None` for `Object.prototype`).
pub(super) fn parent_of(g: &str) -> Option<&'static str> {
    match g {
        "Object" => None,
        "TypeError" | "RangeError" | "SyntaxError" | "ReferenceError" | "EvalError"
        | "URIError" | "AggregateError" => Some("Error"),
        "TypedArray" => Some("Object"),
        g if TYPED_NAMES.contains(&g) => Some("TypedArray"),
        "HTMLElement" => Some("Element"),
        "Element" | "Document" | "Window" => Some("Node"),
        "Node" => Some("Object"),
        _ => Some("Object"),
    }
}

fn native(holder: &V, name: &str) -> V {
    V::Obj(Obj::new(Kind::Bound(holder.clone(), Rc::from(name))))
}

/// An own, non-enumerable property written at creation (no dirty mark).
fn creation_prop(obj: &Rc<Obj>, key: &str, v: V) {
    obj.props.borrow_mut().push((Rc::from(key), v));
    obj.nonenum.borrow_mut().push(Rc::from(key));
}

impl Interp<'_> {
    /// `X.prototype` for the builtin `g`.
    pub(super) fn intrinsic_proto(&mut self, g: &'static str) -> V {
        if let Some((_, v)) = self.w().intrinsic_protos.iter().find(|(k, _)| *k == g) {
            return v.clone();
        }
        let obj = Obj::new(Kind::Host(Host::Proto(g)));
        let v = V::Obj(obj.clone());
        // cache before recursing: `constructor` leads back here
        self.w().intrinsic_protos.push((g, v.clone()));
        if let Some(pn) = parent_of(g) {
            let parent = self.intrinsic_proto(pn);
            *obj.proto.borrow_mut() = Some(parent);
        }
        for m in super::protos::methods_of(g) {
            creation_prop(&obj, m, native(&v, m));
        }
        if g == "TypedArray" {
            for name in ["length", "byteLength", "byteOffset", "buffer"] {
                self.creation_getter(&obj, &v, name, &format!("%get_{name}"));
            }
            // %TypedArray%.prototype.toString is Array.prototype.toString, and values is the iterator
            let array_proto = self.intrinsic_proto("Array");
            if let Some(Found::Data(ts)) = self.find_prop(&array_proto, "toString") {
                creation_prop(&obj, "toString", ts);
            }
            let values = native(&v, "values");
            creation_prop(&obj, "values", values.clone());
            if let Ok(Some(sym)) = self.symbol_static("iterator", &[]) {
                if let Ok(key) = self.to_prop_key(&sym) {
                    creation_prop(&obj, &key, values);
                }
            }
            if let Ok(Some(sym)) = self.symbol_static("toStringTag", &[]) {
                if let Ok(key) = self.to_prop_key(&sym) {
                    self.creation_getter(&obj, &v, &key, "%tag");
                }
            }
        }
        if matches!(
            g,
            "Map"
                | "Set"
                | "WeakMap"
                | "WeakSet"
                | "Promise"
                | "Symbol"
                | "ArrayBuffer"
                | "DataView"
        ) {
            if let Ok(Some(sym)) = self.symbol_static("toStringTag", &[]) {
                if let Ok(key) = self.to_prop_key(&sym) {
                    creation_prop(&obj, &key, V::str(g));
                }
            }
        }
        match g {
            "Object" => {
                let get = native(&v, "%proto_get");
                let set = native(&v, "%proto_set");
                obj.accessors.borrow_mut().push(Accessor {
                    key: Rc::from("__proto__"),
                    get: Some(get),
                    set: Some(set),
                    enumerable: false,
                });
            }
            "Function" => {
                if let Ok(Some(sym)) = self.symbol_static("hasInstance", &[]) {
                    if let Ok(key) = self.to_prop_key(&sym) {
                        creation_prop(&obj, &key, native(&v, "%hasInstance"));
                    }
                }
            }
            "Array" => {
                creation_prop(&obj, "length", V::Num(0.0));
                self.share_builtin(&obj, "values", &["@iterator"]);
                self.creation_unscopables(&obj);
            }
            "String" => {
                creation_prop(&obj, "length", V::Num(0.0));
                if let Ok(Some(sym)) = self.symbol_static("iterator", &[]) {
                    if let Ok(key) = self.to_prop_key(&sym) {
                        creation_prop(&obj, &key, native(&v, "%iter"));
                    }
                }
            }
            "Set" => {
                self.share_builtin(&obj, "values", &["keys", "@iterator"]);
                self.creation_getter(&obj, &v, "size", "%get_size");
            }
            "Symbol" => {
                self.creation_getter(&obj, &v, "description", "%get_description");
                self.creation_to_primitive(&obj, &v);
            }
            "Date" => self.creation_to_primitive(&obj, &v),
            "Map" => {
                self.share_builtin(&obj, "entries", &["@iterator"]);
                self.creation_getter(&obj, &v, "size", "%get_size");
            }
            _ => {}
        }
        if g == "Error" {
            creation_prop(&obj, "message", V::str(""));
        }
        if let Some(elem) = super::bytes::Elem::from_name(g) {
            creation_prop(&obj, "BYTES_PER_ELEMENT", V::Num(elem.size() as f64));
        }
        if parent_of(g) == Some("Error") {
            creation_prop(&obj, "name", V::str(g));
            creation_prop(&obj, "message", V::str(""));
        } else if g == "Error" {
            creation_prop(&obj, "name", V::str("Error"));
        }
        let ctor = self.intrinsic_ctor(g);
        creation_prop(&obj, "constructor", ctor);
        v
    }

    /// An accessor on a prototype at creation: `key` reads through the native `native_name` of `holder`.
    fn creation_getter(&mut self, obj: &Rc<Obj>, holder: &V, key: &str, native_name: &str) {
        let getter = native(holder, native_name);
        obj.accessors.borrow_mut().push(Accessor {
            key: Rc::from(key),
            get: Some(getter),
            set: None,
            enumerable: false,
        });
    }

    /// Makes the prototype's builtin `from` the same function value under the names `to` (`"@iterator"` is
    /// `Symbol.iterator`), as Chrome has them: `Array.prototype[Symbol.iterator] === Array.prototype.values`.
    fn share_builtin(&mut self, obj: &Rc<Obj>, from: &str, to: &[&str]) {
        let Some(f) = obj
            .props
            .borrow()
            .iter()
            .find(|(k, _)| &**k == from)
            .map(|(_, v)| v.clone())
        else {
            return;
        };
        for name in to {
            let key = if *name == "@iterator" {
                match self.symbol_static("iterator", &[]) {
                    Ok(Some(sym)) => match self.to_prop_key(&sym) {
                        Ok(k) => k,
                        Err(_) => continue,
                    },
                    _ => continue,
                }
            } else {
                name.to_string()
            };
            obj.props.borrow_mut().retain(|(k, _)| **k != *key);
            creation_prop(obj, &key, f.clone());
        }
    }

    /// `@@toPrimitive` of Date and Symbol: a native, and not writable.
    fn creation_to_primitive(&mut self, obj: &Rc<Obj>, v: &V) {
        if let Ok(Some(sym)) = self.symbol_static("toPrimitive", &[]) {
            if let Ok(key) = self.to_prop_key(&sym) {
                creation_prop(obj, &key, native(v, "%toPrimitive"));
                obj.readonly.borrow_mut().push(Rc::from(key.as_str()));
            }
        }
    }

    /// `Array.prototype[Symbol.unscopables]`: the names `with` must not look up on the array.
    fn creation_unscopables(&mut self, obj: &Rc<Obj>) {
        let Ok(Some(sym)) = self.symbol_static("unscopables", &[]) else {
            return;
        };
        let Ok(key) = self.to_prop_key(&sym) else {
            return;
        };
        let names = [
            "at",
            "copyWithin",
            "entries",
            "fill",
            "find",
            "findIndex",
            "findLast",
            "findLastIndex",
            "flat",
            "flatMap",
            "includes",
            "keys",
            "toReversed",
            "toSorted",
            "toSpliced",
            "values",
        ];
        let list = V::object(names.iter().map(|n| (*n, V::Bool(true))).collect());
        creation_prop(obj, &key, list);
    }

    /// The builtin constructor (or namespace) `g`, one object per realm.
    pub(super) fn intrinsic_ctor(&mut self, g: &'static str) -> V {
        if let Some((_, v)) = self.w().intrinsic_ctors.iter().find(|(k, _)| *k == g) {
            return v.clone();
        }
        let v = V::host(Host::Global(g));
        self.w().intrinsic_ctors.push((g, v.clone()));
        v
    }

    /// The intrinsic that `v`'s kind inherits from when it has no explicit `[[Prototype]]`.
    pub(super) fn kind_tag(o: &Obj) -> &'static str {
        if let Kind::Host(h) = &*o.kind.borrow() {
            return match h {
                Host::Element(_) => "HTMLElement",
                Host::Document => "Document",
                Host::Window => "Window",
                Host::Proto(_) | Host::Global(_) => "Object",
                _ => "Object",
            };
        }
        match &*o.kind.borrow() {
            Kind::Map(_) if o.props.borrow().iter().any(|(k, _)| &**k == "%weak") => "WeakMap",
            Kind::Set(_) if o.props.borrow().iter().any(|(k, _)| &**k == "%weak") => "WeakSet",
            Kind::Array(_) => "Array",
            Kind::Func(_) | Kind::Bound(..) | Kind::BoundFn(..) => "Function",
            Kind::Set(_) => "Set",
            Kind::Map(_) => "Map",
            Kind::Regex(..) => "RegExp",
            Kind::Promise(_) => "Promise",
            Kind::Symbol(..) => "Symbol",
            Kind::Typed(v) => n_static(v.elem.name()),
            Kind::DataView(_) => "DataView",
            Kind::ArrayBuffer(_) => "ArrayBuffer",
            Kind::Error => {
                let name = o
                    .props
                    .borrow()
                    .iter()
                    .find(|(k, _)| &**k == "name")
                    .map(|(_, v)| v.clone());
                match name {
                    Some(V::Str(n)) => ERROR_NAMES
                        .iter()
                        .find(|e| **e == &*n)
                        .copied()
                        .unwrap_or("Error"),
                    _ => "Error",
                }
            }
            Kind::Plain if o.props.borrow().iter().any(|(k, _)| &**k == "%date") => "Date",
            Kind::Plain if o.props.borrow().iter().any(|(k, _)| &**k == "%bigint") => "BigInt",
            Kind::Plain if o.props.borrow().iter().any(|(k, _)| &**k == "%sym") => "Symbol",
            Kind::Plain => match wrapped(o) {
                Some(V::Num(_)) => "Number",
                Some(V::Str(_)) => "String",
                Some(V::Bool(_)) => "Boolean",
                _ => "Object",
            },
            _ => "Object",
        }
    }

    /// `[[GetPrototypeOf]]` for an object: its explicit prototype, else its kind's intrinsic (`None` for `null`
    /// and for `Object.prototype`).
    pub(super) fn chain_proto(&mut self, v: &V) -> Option<V> {
        let V::Obj(o) = v else { return None };
        if let Some(p) = o.proto.borrow().clone() {
            return Some(p);
        }
        let global = match &*o.kind.borrow() {
            Kind::Host(Host::Global(g)) => Some(*g),
            _ => None,
        };
        if let Some(g) = global {
            return Some(self.ctor_parent(g));
        }
        if o.flags.get() & NULL_PROTO != 0 {
            return None;
        }
        // `Object.prototype` itself is the end of every chain
        if matches!(&*o.kind.borrow(), Kind::Host(Host::Proto("Object"))) {
            return None;
        }
        let tag = Self::kind_tag(o);
        Some(self.intrinsic_proto(tag))
    }

    /// `[[Prototype]]` of a builtin constructor or namespace: `Function.prototype`, the parent constructor
    /// (`%TypedArray%`, `Error`), or `Object.prototype` for a namespace object like `Math`.
    fn ctor_parent(&mut self, g: &'static str) -> V {
        match g {
            "Math" | "JSON" | "Reflect" | "Intl" | "crypto" | "CSS" | "customElements"
            | "NodeFilter" | "indexedDB" => self.intrinsic_proto("Object"),
            g if TYPED_NAMES.contains(&g) => self.intrinsic_ctor("TypedArray"),
            "TypeError" | "RangeError" | "SyntaxError" | "ReferenceError" | "EvalError"
            | "URIError" | "AggregateError" => self.intrinsic_ctor("Error"),
            _ => self.intrinsic_proto("Function"),
        }
    }

    /// The intrinsic prototype of a primitive's type.
    pub(super) fn primitive_proto(&mut self, v: &V) -> Option<V> {
        let tag = match v {
            V::Str(_) => "String",
            V::Num(_) => "Number",
            V::Bool(_) => "Boolean",
            V::BigInt(_) => "BigInt",
            _ => return None,
        };
        Some(self.intrinsic_proto(tag))
    }

    /// True when a prototype on the chain of `v` has been written to (so the page may override a builtin).
    fn chain_has_dirty(&mut self, start: Option<V>) -> bool {
        let mut cur = start;
        while let Some(c) = cur {
            let V::Obj(o) = &c else { return false };
            if o.flags.get() & DIRTY != 0 {
                return true;
            }
            cur = self.chain_proto(&c);
        }
        false
    }

    /// A method or value the page put on a builtin prototype that `this` inherits (not a native method).
    /// Only consulted when some prototype on the chain is dirty.
    pub(super) fn user_proto_lookup(&mut self, this: &V, key: &str) -> R<Option<V>> {
        let start = match this {
            V::Obj(_) => self.chain_proto(this),
            V::Undef | V::Null => return Ok(None),
            prim => self.primitive_proto(prim),
        };
        if !self.chain_has_dirty(start.clone()) {
            return Ok(None);
        }
        let Some(start) = start else { return Ok(None) };
        match self.find_prop(&start, key) {
            // a builtin method left in place is dispatched by name (the fast path)
            Some(Found::Data(f)) if is_native(&f) => Ok(None),
            Some(Found::Data(f)) => Ok(Some(f)),
            Some(Found::Accessor { get: Some(g), .. }) => {
                Ok(Some(self.call(&g, this.clone(), vec![])?))
            }
            _ => Ok(None),
        }
    }

    /// A page-set value on the prototype of a primitive (`'x'.kk`), read before the builtin methods.
    pub(super) fn primitive_user_get(&mut self, obj: &V, key: &str) -> R<Option<V>> {
        if matches!(obj, V::Obj(_) | V::Undef | V::Null) || key == "length" {
            return Ok(None);
        }
        self.user_proto_lookup(obj, key)
    }

    /// `Symbol.toPrimitive`, then `valueOf` and `toString` (in the order `hint` gives) when the page defined one of them
    /// on the object's builtin prototype. `None` when no page function applies.
    pub(super) fn user_to_primitive(&mut self, v: &V, hint: &str) -> R<Option<V>> {
        if let Some(sym) = self.symbol_static("toPrimitive", &[])? {
            let key = self.to_prop_key(&sym)?;
            if let Some(f) = self.user_proto_lookup(v, &key)? {
                if f.is_function() {
                    let r = self.call(&f, v.clone(), vec![V::str(hint)])?;
                    if matches!(r, V::Obj(_)) {
                        return self.type_error("Cannot convert object to primitive value");
                    }
                    return Ok(Some(r));
                }
            }
        }
        // `Object(sym)` converts only through its own @@toPrimitive, which gives the symbol itself
        if v.own("%sym").is_some() {
            return self.type_error("Cannot convert a Symbol value to a string");
        }
        let order = if hint == "string" {
            ["toString", "valueOf"]
        } else {
            ["valueOf", "toString"]
        };
        for name in order {
            if let Some(f) = self.user_proto_lookup(v, name)? {
                if f.is_function() {
                    let r = self.call(&f, v.clone(), vec![])?;
                    if !matches!(r, V::Obj(_)) {
                        return Ok(Some(r));
                    }
                }
            }
        }
        Ok(None)
    }

    /// The intrinsic prototype whose builtin method `key` is inherited by `this` (`None` if there is none).
    pub(super) fn native_holder(&mut self, this: &V, key: &str) -> Option<V> {
        let start = match this {
            V::Obj(_) => self.chain_proto(this),
            V::Undef | V::Null => None,
            prim => self.primitive_proto(prim),
        }?;
        match self.find_prop(&start, key)? {
            Found::Data(V::Obj(o)) => match &*o.kind.borrow() {
                Kind::Bound(h, _) if matches!(h.host_kind(), Some(Host::Proto(_))) => {
                    Some(h.clone())
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// The natives of a builtin prototype that the by-name dispatch does not cover, run on `receiver`.
    /// `None` when `kind.name` is not one of them.
    pub(super) fn proto_native(
        &mut self,
        kind: &str,
        name: &str,
        receiver: &V,
        args: &[V],
    ) -> R<Option<V>> {
        Ok(Some(match (kind, name) {
            (_, n)
                if n.starts_with("%get_")
                    && matches!(receiver.host_kind(), Some(Host::Proto(_))) =>
            {
                if n == "%get_description" {
                    return self.type_error(
                        "Symbol.prototype.description requires that 'this' be a Symbol",
                    );
                }
                return self.type_error(&format!(
                    "getter {} called on an incompatible receiver",
                    &n[5..]
                ));
            }
            ("Object", "%proto_get") => match self
                .chain_proto(receiver)
                .or_else(|| self.primitive_proto(receiver))
            {
                Some(p) => p,
                None => V::Null,
            },
            ("Object", "%proto_set") => {
                if let (V::Obj(o), Some(p)) = (receiver, args.first()) {
                    if matches!(p, V::Obj(_) | V::Null) {
                        set_proto_of(o, p.clone());
                    }
                }
                V::Undef
            }
            ("Symbol", "%toPrimitive") => receiver.clone(),
            // Date's @@toPrimitive: its number for the "number" hint, else its string form
            ("Date", "%toPrimitive") => {
                let hint = match args.first() {
                    Some(V::Str(h)) => h.to_string(),
                    _ => "default".to_string(),
                };
                let name = if hint == "number" {
                    "valueOf"
                } else {
                    "toString"
                };
                self.date_method(receiver, name, &[])?.unwrap_or(V::Undef)
            }
            ("Function", "%hasInstance") => {
                V::Bool(self.instance_of(args.first().unwrap_or(&V::Undef), receiver))
            }
            (_, "%tag") => match receiver {
                V::Obj(o) => V::str(Self::kind_tag(o)),
                _ => V::Undef,
            },
            // a builtin getter on a prototype object itself (`Symbol.prototype.description`) has no receiver value
            (_, n)
                if n.starts_with("%get_")
                    && matches!(receiver.host_kind(), Some(Host::Proto(_))) =>
            {
                V::Undef
            }
            (_, n) if n.starts_with("%get_") => self.get_member(receiver, &n[5..])?,
            ("Object", "valueOf")
            | ("Number", "valueOf")
            | ("String", "valueOf")
            | ("Symbol", "valueOf") => receiver.clone(),
            ("Boolean", "valueOf") => receiver.clone(),
            ("Boolean", "toString") => V::str(if receiver.truthy() { "true" } else { "false" }),
            ("Object", "toLocaleString") => self.call_method(receiver, "toString", vec![])?,
            ("Object", "propertyIsEnumerable") => {
                let key = self.to_prop_key(&args.first().cloned().unwrap_or(V::Undef))?;
                let nonenum =
                    matches!(receiver, V::Obj(o) if o.nonenum.borrow().iter().any(|x| **x == *key));
                V::Bool(self.has_own(receiver, &key) && !nonenum)
            }
            ("Object", "isPrototypeOf") => {
                let mut cur = args.first().cloned().unwrap_or(V::Undef);
                let mut found = false;
                while let Some(p) = self.chain_proto(&cur) {
                    if p.same_obj(receiver) {
                        found = true;
                        break;
                    }
                    cur = p;
                }
                V::Bool(found)
            }
            _ => return Ok(None),
        }))
    }

    /// `new Number(x)`, `new String(x)`, `new Boolean(x)`: an object holding the primitive (`%prim`), with the
    /// intrinsic prototype of its type.
    pub(super) fn construct_wrapper(&mut self, name: &str, args: &[V]) -> R {
        let a = args.first().cloned().unwrap_or(V::Undef);
        let prim = match name {
            "Number" => V::Num(if args.is_empty() {
                0.0
            } else {
                self.to_num(&a)?
            }),
            "String" => V::str(&if args.is_empty() {
                String::new()
            } else {
                self.to_str(&a)?
            }),
            _ => V::Bool(a.truthy()),
        };
        let o = Obj::new(Kind::Plain);
        o.props.borrow_mut().push((Rc::from("%prim"), prim));
        o.nonenum.borrow_mut().push(Rc::from("%prim"));
        Ok(V::Obj(o))
    }

    /// The primitive a wrapper object holds (`Number`, `String`, `Boolean`), or the value itself.
    pub(super) fn unwrap_primitive(v: &V) -> V {
        match v {
            // the prototypes of the wrapper types are themselves wrappers of the empty value
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Host(Host::Proto("Number")) => return V::Num(0.0),
                Kind::Host(Host::Proto("String")) => return V::str(""),
                Kind::Host(Host::Proto("Boolean")) => return V::Bool(false),
                _ => {}
            },
            _ => {}
        }
        match v {
            V::Obj(o) => wrapped(o).unwrap_or_else(|| v.clone()),
            _ => v.clone(),
        }
    }

    /// The keys a `for...in` over `v` visits: its enumerable own keys, then those of each prototype on its chain
    /// (a key is listed once, at its nearest definition).
    pub(super) fn for_in_keys(&mut self, v: &V) -> Vec<V> {
        let mut keys: Vec<String> = Vec::new();
        let mut cur = Some(v.clone());
        let mut first = true;
        while let Some(c) = cur {
            for (k, _) in self.own_entries(&c) {
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
            cur = match &c {
                V::Obj(_) => self.chain_proto(&c),
                V::Str(_) | V::Num(_) | V::Bool(_) | V::BigInt(_) if first => {
                    self.primitive_proto(&c)
                }
                _ => None,
            };
            first = false;
        }
        keys.iter().map(|k| V::str(k)).collect()
    }

    /// Records a write to an intrinsic prototype, so builtins it overrides are looked up on the page's value.
    pub(super) fn note_write(o: &Obj) {
        if matches!(&*o.kind.borrow(), Kind::Host(Host::Proto(_))) {
            o.flags.set(o.flags.get() | DIRTY);
        }
    }
}

/// A builtin method left in place on an intrinsic prototype (`Kind::Bound` on a `Host::Proto`).
pub(super) fn is_native(f: &V) -> bool {
    matches!(f, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Bound(h, _) if matches!(h.host_kind(), Some(Host::Proto(_)))))
}

/// `kind_tag` names are static; the typed-array element names are a fixed list.
fn n_static(n: &str) -> &'static str {
    TYPED_NAMES
        .iter()
        .find(|t| **t == n)
        .copied()
        .unwrap_or("Object")
}

/// `[[SetPrototypeOf]]` for `Object.setPrototypeOf` and `__proto__ =`: an object becomes the prototype, `null`
/// gives an object with no prototype (`NULL_PROTO`), and anything else leaves the intrinsic one.
pub(super) fn set_proto_of(o: &Obj, p: V) {
    let null = matches!(p, V::Null);
    *o.proto.borrow_mut() = if matches!(p, V::Obj(_)) {
        Some(p)
    } else {
        None
    };
    let flags = o.flags.get();
    o.flags.set(if null {
        flags | NULL_PROTO
    } else {
        flags & !NULL_PROTO
    });
}

/// The primitive held by a wrapper object (`%prim`).
pub(super) fn wrapped(o: &Obj) -> Option<V> {
    o.props
        .borrow()
        .iter()
        .find(|(k, _)| &**k == "%prim")
        .map(|(_, v)| v.clone())
}

impl Interp<'_> {
    /// `a instanceof b`: a `Symbol.hasInstance` the page defined on `b` decides, otherwise the prototype chain.
    pub(super) fn instanceof_op(&mut self, a: &V, b: &V) -> R<bool> {
        if let V::Obj(o) = b {
            if !matches!(&*o.kind.borrow(), Kind::Bound(..)) {
                if let Some(sym) = self.symbol_static("hasInstance", &[])? {
                    let key = self.to_prop_key(&sym)?;
                    let h = self.get_member(b, &key)?;
                    if h.is_function()
                        && !matches!(&h, V::Obj(f) if matches!(&*f.kind.borrow(), Kind::Bound(..)))
                    {
                        let r = self.call(&h, b.clone(), vec![a.clone()])?;
                        return Ok(r.truthy());
                    }
                }
            }
        }
        Ok(self.instance_of(a, b))
    }
}

/// The primitive a Number, String or Boolean wrapper (or their prototype object) stands for.
pub(super) fn boxed_prim(v: &V) -> Option<V> {
    let V::Obj(o) = v else { return None };
    if let Some(p) = wrapped(o) {
        return Some(p);
    }
    match &*o.kind.borrow() {
        Kind::Host(Host::Proto("Number" | "String" | "Boolean")) => {
            Some(Interp::unwrap_primitive(v))
        }
        _ => None,
    }
}

impl Interp<'_> {
    /// The `this` a sloppy-mode function sees: the global object for `undefined` and `null`, and an object for a
    /// primitive. Strict code gets the value as it was passed.
    pub(super) fn sloppy_this(&mut self, this: V) -> R<V> {
        Ok(match &this {
            V::Undef | V::Null => V::host(Host::Window),
            V::Num(_) | V::Str(_) | V::Bool(_) => {
                let name = match &this {
                    V::Num(_) => "Number",
                    V::Str(_) => "String",
                    _ => "Boolean",
                };
                self.construct_wrapper(name, std::slice::from_ref(&this))?
            }
            V::BigInt(b) => super::bigint_builtins::bigint_wrapper(b),
            V::Obj(_) => this,
        })
    }
}

impl Interp<'_> {
    /// `name` and `length` of a builtin method value (`Array.prototype.push`), of a bound function (`bound f`), and
    /// of a String wrapper; `None` for any other key.
    pub(super) fn bound_name_length(&mut self, obj: &V, key: &str) -> R<Option<V>> {
        if !matches!(key, "name" | "length") {
            return Ok(None);
        }
        let V::Obj(o) = obj else { return Ok(None) };
        let bound = match &*o.kind.borrow() {
            Kind::Bound(h, m) => Some((h.host_kind(), m.clone())),
            _ => None,
        };
        if let Some((holder, m)) = bound {
            let Some(Host::Proto(g) | Host::Global(g)) = holder else {
                return Ok(None);
            };
            // an accessor's getter is named `get <property>`
            if let Some(prop) = m.strip_prefix("%get_") {
                return Ok(Some(if key == "name" {
                    V::str(&format!("get {prop}"))
                } else {
                    V::Num(0.0)
                }));
            }
            if m.as_ref() == "%tag" {
                return Ok(Some(if key == "name" {
                    V::str("get [Symbol.toStringTag]")
                } else {
                    V::Num(0.0)
                }));
            }
            return Ok(Some(if key == "name" {
                V::str(&m)
            } else {
                V::Num(super::protos::method_length(g, &m))
            }));
        }
        let target = match &*o.kind.borrow() {
            Kind::BoundFn(t, _, a) => Some((t.clone(), a.len())),
            _ => None,
        };
        if let Some((t, nargs)) = target {
            if key == "name" {
                let n = self.get_member(&t, "name")?;
                let n = self.to_str(&n)?;
                return Ok(Some(V::str(&format!("bound {n}"))));
            }
            let l = match self.get_member(&t, "length")? {
                V::Num(n) => (n - nargs as f64).max(0.0),
                _ => 0.0,
            };
            return Ok(Some(V::Num(l)));
        }
        if key == "length" {
            if let Some(V::Str(s)) = wrapped(o) {
                return Ok(Some(V::Num(s.encode_utf16().count() as f64)));
            }
        }
        Ok(None)
    }
}

/// `Object(sym)`: an object holding the symbol (`%sym`), with the Symbol prototype.
pub(super) fn symbol_wrapper(sym: &V) -> V {
    let o = Obj::new(Kind::Plain);
    o.props.borrow_mut().push((Rc::from("%sym"), sym.clone()));
    o.nonenum.borrow_mut().push(Rc::from("%sym"));
    V::Obj(o)
}

/// Gives a function value its `name` (a property of its own, not enumerable), unless it already has one.
pub(super) fn name_function(f: &V, name: &str) {
    let V::Obj(o) = f else { return };
    if !matches!(&*o.kind.borrow(), Kind::Func(_))
        || o.props.borrow().iter().any(|(k, _)| &**k == "name")
    {
        return;
    }
    o.props.borrow_mut().push((Rc::from("name"), V::str(name)));
    o.nonenum.borrow_mut().push(Rc::from("name"));
}

/// The source text of a function: a class's own (`%src`), else the definition's.
pub(super) fn function_source(o: &Obj, def_source: &Rc<str>) -> Rc<str> {
    match o.props.borrow().iter().find(|(k, _)| &**k == "%src") {
        Some((_, V::Str(s))) => s.clone(),
        _ => def_source.clone(),
    }
}
