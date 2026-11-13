//! Typed arrays over a shared byte store (see `bytes.rs`): construction, element access, the methods, and the statics.
//!
//! Element reads and writes go to the buffer directly. Methods that only read run on a copy of the elements (through
//! the `Array` implementation); mutators write the copy back. `subarray` and `buffer` share the bytes; `slice`, `map`,
//! `filter`, `from` and `of` make new buffers.

use super::bytes::{ByteStore, Elem, View};
use super::eval::*;
use super::host::arg;
use super::value::*;

/// The typed-array view behind a value, if it is one.
pub(super) fn typed_view(v: &V) -> Option<View> {
    match v {
        V::Obj(o) => match &*o.kind.borrow() {
            Kind::Typed(view) => Some(view.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// How an own property name reads on a typed array or `DataView` index: `Some(Some(i))` for an index,
/// `Some(None)` for a numeric string that is not an index (`-1`, `1.5`, `-0`, `NaN`), `None` for other names.
pub(super) fn canonical_index(key: &str) -> Option<Option<usize>> {
    if let Ok(i) = key.parse::<usize>() {
        return Some(if i.to_string() == key { Some(i) } else { None });
    }
    let numeric = key == "-0"
        || key == "NaN"
        || key == "Infinity"
        || key == "-Infinity"
        || (key.parse::<f64>().is_ok()
            && (key.starts_with('-') || key.contains('.') || key.contains('e')));
    if numeric {
        Some(None)
    } else {
        None
    }
}

/// The value of a typed array's own property `key` (an index, or `length`, `byteLength`, `byteOffset`, `buffer`,
/// `BYTES_PER_ELEMENT`), or `None` when it is a method or unknown.
pub(super) fn view_prop(view: &View, is_dataview: bool, key: &str) -> Option<V> {
    if !is_dataview {
        if let Some(idx) = canonical_index(key) {
            return Some(match idx {
                Some(i) => view.get(i).unwrap_or(V::Undef),
                None => V::Undef,
            });
        }
    }
    let size = view.elem.size();
    let len = view.length();
    Some(match key {
        "length" if !is_dataview => V::Num(len as f64),
        "byteLength" => V::Num(if is_dataview { len } else { len * size } as f64),
        "byteOffset" => V::Num(if view.detached() { 0 } else { view.off } as f64),
        "buffer" => view.buf.clone(),
        "BYTES_PER_ELEMENT" if !is_dataview => V::Num(size as f64),
        _ => return None,
    })
}

/// Resolves a relative index argument (negative counts from the end) against `len`, clamped to `0..=len`.
pub(super) fn rel_index(n: f64, len: usize) -> usize {
    let len_f = len as f64;
    let k = if n.is_nan() { 0.0 } else { n.trunc() };
    if k < 0.0 {
        (len_f + k).max(0.0) as usize
    } else {
        k.min(len_f) as usize
    }
}

impl Interp<'_> {
    /// A new zeroed `ArrayBuffer` object of `len` bytes. Past the caps this throws a `RangeError`.
    pub(super) fn new_buffer(&mut self, len: usize) -> R {
        match ByteStore::zeroed(len) {
            Ok(st) => Ok(V::Obj(Obj::new(Kind::ArrayBuffer(st)))),
            Err(_) => throw(self, "RangeError", "Array buffer allocation failed"),
        }
    }

    /// A new `ArrayBuffer` object that takes ownership of `bytes`.
    pub(super) fn buffer_from_bytes(&mut self, bytes: Vec<u8>) -> V {
        V::Obj(Obj::new(Kind::ArrayBuffer(ByteStore::from_vec(bytes))))
    }

    /// A typed-array object of `elem` over `buf` at byte offset `off`, `len` elements long.
    pub(super) fn typed_obj(&mut self, elem: Elem, buf: V, off: usize, len: usize) -> V {
        V::Obj(Obj::new(Kind::Typed(View {
            buf,
            elem,
            off,
            len,
        })))
    }

    /// The bit pattern a value is stored as in an element of `elem`: ToBigInt for the BigInt kinds, ToNumber otherwise.
    pub(super) fn element_bits(&mut self, elem: Elem, v: &V) -> R<u64> {
        if elem.is_big() {
            let b = self.to_bigint(v)?;
            Ok(Elem::bits_of_big(&b))
        } else {
            let n = self.to_num(v)?;
            Ok(elem.bits_of_num(n))
        }
    }

    /// A new typed array of `elem` holding `items` (each converted to the element type).
    pub(super) fn typed_from_items(&mut self, elem: Elem, items: &[V]) -> R {
        let buf = self.new_buffer(items.len() * elem.size())?;
        let view = View {
            buf: buf.clone(),
            elem,
            off: 0,
            len: items.len(),
        };
        for (i, v) in items.iter().enumerate() {
            let bits = self.element_bits(elem, v)?;
            view.set_bits(i, bits);
        }
        Ok(self.typed_obj(elem, buf, 0, items.len()))
    }

    /// Writes `items` into the elements of `view` from index 0 (each converted to the element type).
    fn write_items(&mut self, view: &View, items: &[V]) -> R<()> {
        for (i, v) in items.iter().enumerate() {
            let bits = self.element_bits(view.elem, v)?;
            view.set_bits(i, bits);
        }
        Ok(())
    }

    /// `new Int8Array(...)` and the rest: a length, an `ArrayBuffer` (with offset and length), another typed array,
    /// or an iterable of values.
    pub(super) fn construct_typed(&mut self, name: &str, args: &[V]) -> R {
        let Some(elem) = Elem::from_name(name) else {
            return self.type_error("not a typed array");
        };
        let a0 = arg(args, 0);
        match &a0 {
            V::Undef => self.typed_from_items(elem, &[]),
            V::Obj(o) => {
                let kind_is_buffer = matches!(&*o.kind.borrow(), Kind::ArrayBuffer(_));
                if kind_is_buffer {
                    return self.typed_on_buffer(elem, &a0, args);
                }
                let src = typed_view(&a0);
                let items = match &src {
                    Some(v) => {
                        if v.elem.is_big() != elem.is_big() {
                            return self.type_error(
                                "Cannot mix BigInt and other types, use explicit conversions",
                            );
                        }
                        v.items()
                    }
                    None => self.source_items(&a0)?,
                };
                self.typed_from_items(elem, &items)
            }
            _ => {
                let n = self.to_num(&a0)?;
                let n = if n.is_nan() { 0.0 } else { n.trunc() };
                if n < 0.0 || n > f64::from(u32::MAX) {
                    return throw(
                        self,
                        "RangeError",
                        &format!("Invalid typed array length: {}", num_to_string(n)),
                    );
                }
                let len = n as usize;
                let buf = self.new_buffer(len * elem.size())?;
                Ok(self.typed_obj(elem, buf, 0, len))
            }
        }
    }

    /// `new Uint8Array(buffer, byteOffset?, length?)`: a view on the buffer's bytes.
    fn typed_on_buffer(&mut self, elem: Elem, buf: &V, args: &[V]) -> R {
        let size = elem.size();
        let buflen = match View::with_store(buf, |st| (st.len(), st.detached.get())) {
            Some((_, true)) => {
                return self.type_error("Cannot perform Construct on a detached ArrayBuffer")
            }
            Some((n, false)) => n,
            None => 0,
        };
        let off_n = match args.get(1) {
            Some(v) if !matches!(v, V::Undef) => self.to_num(v)?,
            _ => 0.0,
        };
        if off_n < 0.0 || !off_n.is_finite() {
            return throw(
                self,
                "RangeError",
                &format!(
                    "Start offset {} is outside the bounds of the buffer",
                    num_to_string(off_n)
                ),
            );
        }
        let off = off_n as usize;
        if off % size != 0 {
            return throw(
                self,
                "RangeError",
                &format!(
                    "start offset of {} should be a multiple of {size}",
                    elem.name()
                ),
            );
        }
        let len = match args.get(2) {
            Some(v) if !matches!(v, V::Undef) => {
                let n = self.to_num(v)?;
                if n < 0.0 || !n.is_finite() || off + n as usize * size > buflen {
                    return throw(
                        self,
                        "RangeError",
                        &format!("Invalid typed array length: {}", num_to_string(n)),
                    );
                }
                n as usize
            }
            _ => {
                if off > buflen {
                    return throw(
                        self,
                        "RangeError",
                        &format!("Start offset {off} is outside the bounds of the buffer"),
                    );
                }
                if (buflen - off) % size != 0 {
                    return throw(
                        self,
                        "RangeError",
                        &format!(
                            "byte length of {} should be a multiple of {size}",
                            elem.name()
                        ),
                    );
                }
                (buflen - off) / size
            }
        };
        Ok(self.typed_obj(elem, buf.clone(), off, len))
    }

    /// The values of a constructor or `from` source: an iterable's values, or for a plain object without an iterator
    /// its array-like `length` and indexes.
    pub(super) fn source_items(&mut self, v: &V) -> R<Vec<V>> {
        match v {
            V::Str(_) => return self.iterate(v),
            V::Undef | V::Null => {
                return self.type_error(&format!(
                    "{} is not iterable",
                    if matches!(v, V::Null) {
                        "null"
                    } else {
                        "undefined"
                    }
                ))
            }
            V::Obj(o) => {
                // arrays, typed arrays, collections, host lists and generators are iterated as they are
                let direct = v.is_array()
                    || v.own("%coro").is_some()
                    || v.own("%gen_items").is_some()
                    || v.host_kind().is_some()
                    || matches!(
                        &*o.kind.borrow(),
                        Kind::Typed(_)
                            | Kind::Set(_)
                            | Kind::Map(_)
                            | Kind::Proxy(..)
                            | Kind::Coro(_)
                    );
                if !direct {
                    let m = self.get_member(v, super::objects::SYM_ITERATOR)?;
                    if m.is_function() {
                        return self.iterate(v);
                    }
                    if !matches!(m, V::Undef | V::Null) {
                        return self.type_error(
                            "object is not iterable (cannot read property Symbol(Symbol.iterator))",
                        );
                    }
                    // no iterator: an array-like, by its `length` and indexes
                    let n = self.get_member(v, "length")?;
                    let n = self.to_num(&n)?;
                    let n = if n.is_nan() { 0.0 } else { n.trunc().max(0.0) };
                    let mut out = Vec::new();
                    for i in 0..n as usize {
                        out.push(self.get_member(v, &i.to_string())?);
                    }
                    return Ok(out);
                }
            }
            // a number or boolean is read as an object without a `length`: no items
            _ => return Ok(Vec::new()),
        }
        self.iterate(v)
    }

    /// `%TypedArray%.from` / `.of`: the one native both `Uint8Array.from` and `Object.getPrototypeOf(Uint8Array).from`
    /// name. The result type comes from the receiver (`this`), the constructor it is called on.
    pub(super) fn typed_shared_static(&mut self, method: &str, this: &V, args: &[V]) -> R {
        match this.host_kind() {
            Some(Host::Global(g)) if super::webobjs::TYPED.contains(&g) => {
                Ok(self.typed_static(g, method, args)?.unwrap_or(V::Undef))
            }
            Some(Host::Global("TypedArray")) => {
                self.type_error("Abstract class TypedArray not directly constructable")
            }
            _ if !this.is_function() => {
                let d = if matches!(this, V::Obj(_)) {
                    "#<Object>".to_string()
                } else {
                    self.to_str(this).unwrap_or_default()
                };
                self.type_error(&format!("{d} is not a constructor"))
            }
            _ => self.type_error(&format!(
                "Method %TypedArray%.{method} called on incompatible receiver [object Array]"
            )),
        }
    }

    /// `Uint8Array.fromHex(string)` and `Uint8Array.fromBase64(string, options?)`.
    fn typed_from_text(&mut self, method: &str, args: &[V]) -> R {
        let V::Str(text) = arg(args, 0) else {
            return self.type_error(&format!(
                "Uint8Array.{method}: first argument must be a string"
            ));
        };
        let bytes: Vec<u8> = if method == "fromHex" {
            let t = text.as_bytes();
            let digit = |c: u8| (c as char).to_digit(16);
            if t.len() % 2 != 0 || t.iter().any(|c| digit(*c).is_none()) {
                return throw(
                    self,
                    "SyntaxError",
                    "Input string must contain hex characters in even length",
                );
            }
            t.chunks(2)
                .map(|p| (digit(p[0]).unwrap_or(0) * 16 + digit(p[1]).unwrap_or(0)) as u8)
                .collect()
        } else {
            let opts = arg(args, 1);
            let alphabet = if matches!(opts, V::Obj(_)) {
                self.get_member(&opts, "alphabet")?
            } else {
                V::Undef
            };
            let url = matches!(&alphabet, V::Str(a) if &**a == "base64url");
            let mut acc = 0u32;
            let mut nbits = 0;
            let mut out = Vec::new();
            let mut pad = 0;
            for c in text
                .chars()
                .filter(|c| !matches!(c, ' ' | '\t' | '\n' | '\x0c' | '\r'))
            {
                let v = match c {
                    'A'..='Z' => c as u32 - 'A' as u32,
                    'a'..='z' => c as u32 - 'a' as u32 + 26,
                    '0'..='9' => c as u32 - '0' as u32 + 52,
                    '+' if !url => 62,
                    '/' if !url => 63,
                    '-' if url => 62,
                    '_' if url => 63,
                    '=' => {
                        pad += 1;
                        continue;
                    }
                    _ => return throw(
                        self,
                        "SyntaxError",
                        "Uint8Array.fromBase64: string contains characters outside the alphabet",
                    ),
                };
                if pad > 0 {
                    return throw(
                        self,
                        "SyntaxError",
                        "Uint8Array.fromBase64: string has data after padding",
                    );
                }
                acc = (acc << 6) | v;
                nbits += 6;
                if nbits >= 8 {
                    nbits -= 8;
                    out.push((acc >> nbits) as u8);
                    acc &= (1 << nbits) - 1;
                }
            }
            if nbits == 6 {
                return throw(
                    self,
                    "SyntaxError",
                    "Uint8Array.fromBase64: string is not correctly padded",
                );
            }
            out
        };
        let items: Vec<V> = bytes.into_iter().map(|b| V::Num(b as f64)).collect();
        self.typed_from_items(Elem::U8, &items)
    }

    /// `Uint8Array.from(source, mapFn?)` and `Uint8Array.of(...items)`.
    pub(super) fn typed_static(&mut self, name: &str, method: &str, args: &[V]) -> R<Option<V>> {
        let Some(elem) = Elem::from_name(name) else {
            return Ok(None);
        };
        if name == "Uint8Array" && matches!(method, "fromHex" | "fromBase64") {
            return self.typed_from_text(method, args).map(Some);
        }
        let items = match method {
            "from" => {
                let f = arg(args, 1);
                if !matches!(f, V::Undef) && !f.is_function() {
                    let d = self.to_str(&f).unwrap_or_default();
                    return self.type_error(&format!("{d} is not a function"));
                }
                let this_arg = arg(args, 2);
                let mut out = Vec::new();
                for (i, v) in self.source_items(&arg(args, 0))?.into_iter().enumerate() {
                    let v = if f.is_function() {
                        self.call(&f, this_arg.clone(), vec![v, V::Num(i as f64)])?
                    } else {
                        v
                    };
                    out.push(v);
                }
                out
            }
            "of" => args.to_vec(),
            _ => return Ok(None),
        };
        Ok(Some(self.typed_from_items(elem, &items)?))
    }

    /// `ta[key] = v` for a typed array: an index stores (converted first); other canonical numeric keys are dropped.
    /// Returns `false` for an ordinary property name, which the caller stores as a property.
    pub(super) fn typed_store(&mut self, view: &View, key: &str, v: &V) -> R<bool> {
        let Some(idx) = canonical_index(key) else {
            return Ok(false);
        };
        let bits = self.element_bits(view.elem, v)?;
        if let Some(i) = idx {
            view.set_bits(i, bits);
        }
        Ok(true)
    }

    /// The methods of a typed array. `None` for a name that is not one of them (the caller then uses the `Array` ones).
    pub(super) fn typed_method(
        &mut self,
        this: &V,
        view: &View,
        name: &str,
        args: &[V],
    ) -> R<Option<V>> {
        let len = view.length();
        let elem = view.elem;
        Ok(Some(match name {
            "subarray" => {
                let s = rel_index(self.num_or(args.first(), 0.0)?, len);
                let e = rel_index(self.num_or(args.get(1), len as f64)?, len);
                let n = e.saturating_sub(s);
                self.typed_obj(elem, view.buf.clone(), view.off + s * elem.size(), n)
            }
            "slice" => {
                let s = rel_index(self.num_or(args.first(), 0.0)?, len);
                let e = rel_index(self.num_or(args.get(1), len as f64)?, len);
                let items: Vec<V> = (s..e.max(s)).filter_map(|i| view.get(i)).collect();
                self.typed_from_items(elem, &items)?
            }
            "map" => {
                let f = arg(args, 0);
                let mut out = Vec::with_capacity(len);
                for (i, x) in view.items().into_iter().enumerate() {
                    out.push(self.call(
                        &f,
                        arg(args, 1),
                        vec![x, V::Num(i as f64), this.clone()],
                    )?);
                }
                self.typed_from_items(elem, &out)?
            }
            "filter" => {
                let f = arg(args, 0);
                let mut out = Vec::new();
                for (i, x) in view.items().into_iter().enumerate() {
                    if self
                        .call(
                            &f,
                            arg(args, 1),
                            vec![x.clone(), V::Num(i as f64), this.clone()],
                        )?
                        .truthy()
                    {
                        out.push(x);
                    }
                }
                self.typed_from_items(elem, &out)?
            }
            "set" => {
                let off = self.num_or(args.get(1), 0.0)?;
                let src = match typed_view(&arg(args, 0)) {
                    Some(v) => v.items(),
                    None => self.iterate(&arg(args, 0))?,
                };
                if off < 0.0 || src.len() as f64 + off > len as f64 {
                    return throw(self, "RangeError", "offset is out of bounds").map(Some);
                }
                let off = off as usize;
                // convert every value before writing, so an overlap with the source reads the old bytes
                let mut bits = Vec::with_capacity(src.len());
                for v in &src {
                    bits.push(self.element_bits(elem, v)?);
                }
                for (i, b) in bits.into_iter().enumerate() {
                    view.set_bits(off + i, b);
                }
                V::Undef
            }
            "fill" => {
                let bits = self.element_bits(elem, &arg(args, 0))?;
                let s = rel_index(self.num_or(args.get(1), 0.0)?, len);
                let e = rel_index(self.num_or(args.get(2), len as f64)?, len);
                for i in s..e.max(s) {
                    view.set_bits(i, bits);
                }
                this.clone()
            }
            "sort" => {
                let mut items = view.items();
                if args.first().is_some_and(|f| !matches!(f, V::Undef)) {
                    let tmp = V::array(items);
                    self.array_method(&tmp, "sort", args)?;
                    items = tmp.array_items().unwrap_or_default();
                } else {
                    items.sort_by(|a, b| numeric_order(a, b));
                }
                self.write_items(view, &items)?;
                this.clone()
            }
            "reverse" => {
                let mut items = view.items();
                items.reverse();
                self.write_items(view, &items)?;
                this.clone()
            }
            "toSorted" | "toReversed" => {
                let copy = self.typed_from_items(elem, &view.items())?;
                let Some(cv) = typed_view(&copy) else {
                    return Ok(None);
                };
                self.typed_method(
                    &copy,
                    &cv,
                    if name == "toSorted" {
                        "sort"
                    } else {
                        "reverse"
                    },
                    args,
                )?;
                copy
            }
            "with" => {
                let rel = self.to_num(&arg(args, 0))?;
                let rel = if rel.is_nan() { 0.0 } else { rel.trunc() };
                let idx = if rel < 0.0 { len as f64 + rel } else { rel };
                let bits = self.element_bits(elem, &arg(args, 1))?;
                if idx < 0.0 || idx >= len as f64 {
                    return throw(self, "RangeError", "Invalid typed array index");
                }
                let copy = self.typed_from_items(elem, &view.items())?;
                let Some(cv) = typed_view(&copy) else {
                    return Ok(None);
                };
                cv.set_bits(idx as usize, bits);
                copy
            }
            "copyWithin" => {
                let mut items = view.items();
                let target = rel_index(self.num_or(args.first(), 0.0)?, len);
                let start = rel_index(self.num_or(args.get(1), 0.0)?, len);
                let end = rel_index(self.num_or(args.get(2), len as f64)?, len);
                let count = end.saturating_sub(start).min(len - target);
                let src: Vec<V> = items[start..start + count].to_vec();
                items[target..target + count].clone_from_slice(&src);
                self.write_items(view, &items)?;
                this.clone()
            }
            // callback methods read one element per call (no copy of the whole array up front)
            "forEach" | "every" | "some" | "find" | "findIndex" => {
                let f = arg(args, 0);
                let t = arg(args, 1);
                for i in 0..len {
                    let x = view.get(i).unwrap_or(V::Undef);
                    let r = self.call(
                        &f,
                        t.clone(),
                        vec![x.clone(), V::Num(i as f64), this.clone()],
                    )?;
                    match name {
                        "every" if !r.truthy() => return Ok(Some(V::Bool(false))),
                        "some" if r.truthy() => return Ok(Some(V::Bool(true))),
                        "find" if r.truthy() => return Ok(Some(x)),
                        "findIndex" if r.truthy() => return Ok(Some(V::Num(i as f64))),
                        _ => {}
                    }
                }
                match name {
                    "every" => V::Bool(true),
                    "some" => V::Bool(false),
                    "findIndex" => V::Num(-1.0),
                    _ => V::Undef,
                }
            }
            "reduce" => {
                let f = arg(args, 0);
                let (mut acc, start) = match args.get(1) {
                    Some(init) => (init.clone(), 0),
                    None if len == 0 => {
                        return self
                            .type_error("Reduce of empty array with no initial value")
                            .map(Some)
                    }
                    None => (view.get(0).unwrap_or(V::Undef), 1),
                };
                for i in start..len {
                    let x = view.get(i).unwrap_or(V::Undef);
                    acc = self.call(&f, V::Undef, vec![acc, x, V::Num(i as f64), this.clone()])?;
                }
                acc
            }
            // the read-only methods: run the Array implementation on a copy
            "join" | "toString" | "toLocaleString" | "indexOf" | "lastIndexOf" | "includes"
            | "reduceRight" | "findLast" | "findLastIndex" | "at" | "keys" | "values"
            | "entries" => {
                let tmp = V::array(view.items());
                let name = if name == "toLocaleString" {
                    "join"
                } else {
                    name
                };
                return self.array_method(&tmp, name, args);
            }
            _ => return Ok(None),
        }))
    }

    /// A ToNumber argument, or `default` when absent or undefined.
    fn num_or(&mut self, v: Option<&V>, default: f64) -> R<f64> {
        match v {
            Some(v) if !matches!(v, V::Undef) => self.to_num(v),
            _ => Ok(default),
        }
    }
}

/// The default `sort` order of a typed array: numeric, with NaN last and -0 before +0 (BigInt kinds compare as BigInt).
fn numeric_order(a: &V, b: &V) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        (V::Num(x), V::Num(y)) => {
            if x.is_nan() || y.is_nan() {
                return x.is_nan().cmp(&y.is_nan());
            }
            if x == y {
                return y.is_sign_negative().cmp(&x.is_sign_negative());
            }
            x.partial_cmp(y).unwrap_or(Ordering::Equal)
        }
        (V::BigInt(x), V::BigInt(y)) => match (x.as_i64(), y.as_i64()) {
            (Some(p), Some(q)) => p.cmp(&q),
            _ => {
                let (p, q) = (x.to_f64(), y.to_f64());
                p.partial_cmp(&q).unwrap_or(Ordering::Equal)
            }
        },
        _ => Ordering::Equal,
    }
}

/// `true` when `key` is an index of the typed array `o` that is in range.
pub(super) fn is_typed_index(o: &V, key: &str) -> bool {
    match typed_view(o) {
        Some(view) => matches!(canonical_index(key), Some(Some(i)) if i < view.length()),
        None => false,
    }
}
