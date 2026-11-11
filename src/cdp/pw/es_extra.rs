//! ECMAScript 2022–2025 additions: non-mutating array methods, `Set` algebra, `groupBy`, `Promise.withResolvers`.

use super::eval::*;
use super::host::arg;
use super::value::*;

impl Interp<'_> {
    pub(super) fn array_extra(&mut self, this: &V, items: &[V], name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        let len = items.len() as i64;
        let rel = |me: &mut Self, v: &V, default: i64| -> R<i64> {
            if matches!(v, V::Undef) {
                return Ok(default);
            }
            let n = me.to_num(v)?;
            let n = if n.is_nan() { 0 } else { n.trunc() as i64 };
            Ok(if n < 0 { (len + n).max(0) } else { n.min(len) })
        };
        Ok(Some(match name {
            "toSorted" => {
                let copy = V::array(items.to_vec());
                self.array_method(&copy, "sort", args)?;
                copy
            }
            "toReversed" => V::array(items.iter().rev().cloned().collect()),
            "toSpliced" => {
                let copy = V::array(items.to_vec());
                self.array_method(&copy, "splice", args)?;
                copy
            }
            "with" => {
                let i = self.to_num(&a0)?;
                let i = if i < 0.0 { len as f64 + i } else { i };
                if i < 0.0 || i >= len as f64 {
                    return throw(self, "RangeError", "Invalid index : out of range");
                }
                let mut v = items.to_vec();
                v[i as usize] = arg(args, 1);
                V::array(v)
            }
            "findLastIndex" => {
                for i in (0..items.len()).rev() {
                    if self.call(&a0, V::Undef, vec![items[i].clone(), V::Num(i as f64), this.clone()])?.truthy() {
                        return Ok(Some(V::Num(i as f64)));
                    }
                }
                V::Num(-1.0)
            }
            "reduceRight" => {
                let mut idx: Vec<usize> = (0..items.len()).rev().collect();
                let mut acc = match args.get(1) {
                    Some(init) => init.clone(),
                    None => match idx.first().copied() {
                        Some(i) => {
                            idx.remove(0);
                            items[i].clone()
                        }
                        None => return self.type_error("Reduce of empty array with no initial value").map(Some),
                    },
                };
                for i in idx {
                    acc = self.call(&a0, V::Undef, vec![acc, items[i].clone(), V::Num(i as f64), this.clone()])?;
                }
                acc
            }
            "copyWithin" => {
                let target = rel(self, &a0, 0)? as usize;
                let start = rel(self, &arg(args, 1), 0)? as usize;
                let end = rel(self, &arg(args, 2), len)? as usize;
                let chunk: Vec<V> = items.get(start..end.max(start)).unwrap_or(&[]).to_vec();
                if let V::Obj(o) = this {
                    if let Kind::Array(a) = &mut *o.kind.borrow_mut() {
                        for (k, v) in chunk.into_iter().enumerate() {
                            if target + k < a.len() {
                                a[target + k] = v;
                            }
                        }
                    }
                }
                this.clone()
            }
            _ => return Ok(None),
        }))
    }

    pub(super) fn set_extra(&mut self, this: &V, mine: &[V], name: &str, other: &V) -> R<Option<V>> {
        if !matches!(name, "union" | "intersection" | "difference" | "symmetricDifference" | "isSubsetOf" | "isSupersetOf" | "isDisjointFrom") {
            return Ok(None);
        }
        let _ = this;
        let theirs: Vec<V> = match other {
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Set(s) => s.clone(),
                Kind::Map(m) => m.iter().map(|(k, _)| k.clone()).collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        let has = |l: &[V], x: &V| l.iter().any(|y| same_value_zero(x, y));
        let set = |v: Vec<V>| V::Obj(Obj::new(Kind::Set(v)));
        Ok(Some(match name {
            "union" => {
                let mut r = mine.to_vec();
                for x in &theirs {
                    if !has(&r, x) {
                        r.push(x.clone());
                    }
                }
                set(r)
            }
            "intersection" => set(mine.iter().filter(|x| has(&theirs, x)).cloned().collect()),
            "difference" => set(mine.iter().filter(|x| !has(&theirs, x)).cloned().collect()),
            "symmetricDifference" => {
                let mut r: Vec<V> = mine.iter().filter(|x| !has(&theirs, x)).cloned().collect();
                r.extend(theirs.iter().filter(|x| !has(mine, x)).cloned());
                set(r)
            }
            "isSubsetOf" => V::Bool(mine.iter().all(|x| has(&theirs, x))),
            "isSupersetOf" => V::Bool(theirs.iter().all(|x| has(mine, x))),
            _ => V::Bool(!mine.iter().any(|x| has(&theirs, x))),
        }))
    }

    pub(super) fn group_by(&mut self, as_map: bool, items: &V, f: &V) -> R {
        let mut groups: Vec<(V, Vec<V>)> = Vec::new();
        for (i, x) in self.iterate(items)?.into_iter().enumerate() {
            let k = self.call(f, V::Undef, vec![x.clone(), V::Num(i as f64)])?;
            let k = if as_map { k } else { V::str(&self.to_prop_key(&k)?) };
            match groups.iter_mut().find(|(g, _)| same_value_zero(g, &k)) {
                Some((_, v)) => v.push(x),
                None => groups.push((k, vec![x])),
            }
        }
        if as_map {
            return Ok(V::Obj(Obj::new(Kind::Map(groups.into_iter().map(|(k, v)| (k, V::array(v))).collect()))));
        }
        let o = V::object(vec![]);
        for (k, v) in groups {
            if let V::Str(s) = k {
                o.set_own(&s, V::array(v));
            }
        }
        Ok(o)
    }

    pub(super) fn promise_with_resolvers(&mut self) -> V {
        let p = self.new_promise();
        let mk = |mode: &str| {
            let holder = V::object(vec![("%pres", p.clone()), ("%mode", V::str(mode))]);
            V::Obj(Obj::new(Kind::Bound(holder, std::rc::Rc::from("settle"))))
        };
        V::object(vec![("promise", p.clone()), ("resolve", mk("resolve")), ("reject", mk("reject"))])
    }

    pub(super) fn promise_settle_fn(&mut self, this: &V, args: &[V]) -> R<Option<V>> {
        let Some(p) = this.own("%pres") else { return Ok(None) };
        let v = arg(args, 0);
        if matches!(this.own("%mode"), Some(V::Str(m)) if &*m == "reject") {
            if Self::promise_state(&p) == Some("pending") {
                self.settle_promise(&p, v, true);
            }
        } else {
            self.resolve_promise(&p, v);
        }
        Ok(Some(V::Undef))
    }
}

/// The `DataView` byte layout of a getter or setter name: `(size, signed, float)` for `getInt16` and the like.
fn dataview_kind(name: &str) -> Option<(usize, bool, bool)> {
    let ty = name.strip_prefix("get").or_else(|| name.strip_prefix("set"))?;
    Some(match ty {
        "Int8" => (1, true, false),
        "Uint8" => (1, false, false),
        "Int16" => (2, true, false),
        "Uint16" => (2, false, false),
        "Int32" => (4, true, false),
        "Uint32" => (4, false, false),
        "Float32" => (4, true, true),
        "Float64" => (8, true, true),
        _ => return None,
    })
}

impl Interp<'_> {
    /// `new DataView(buffer, byteOffset?, byteLength?)`: a window on an `ArrayBuffer`'s bytes, shared with the buffer.
    pub(super) fn construct_dataview(&mut self, args: &[V]) -> R {
        let buf = arg(args, 0);
        let Some(bytes) = buf.own("%abytes") else {
            return self.type_error("First argument to DataView constructor must be an ArrayBuffer");
        };
        let total = bytes.array_items().map_or(0, |b| b.len());
        let off = match args.get(1) {
            Some(v) if !matches!(v, V::Undef) => self.to_num(v)?.max(0.0) as usize,
            _ => 0,
        };
        if off > total {
            return throw(self, "RangeError", &format!("Start offset {off} is outside the bounds of the buffer"));
        }
        let len = match args.get(2) {
            Some(v) if !matches!(v, V::Undef) => self.to_num(v)?.max(0.0) as usize,
            _ => total - off,
        };
        if off + len > total {
            return throw(self, "RangeError", &format!("Invalid DataView length {len}"));
        }
        Ok(V::object(vec![
            ("%dv", V::Bool(true)),
            ("buffer", buf),
            ("byteOffset", V::Num(off as f64)),
            ("byteLength", V::Num(len as f64)),
        ]))
    }

    /// `DataView.prototype` getters and setters (`getUint16(offset, littleEndian)`, `setFloat64(offset, value, littleEndian)`).
    pub(super) fn dataview_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        if matches!(name, "getBigInt64" | "getBigUint64" | "setBigInt64" | "setBigUint64") {
            return self.dataview_bigint(this, name, args);
        }
        let Some((size, signed, float)) = dataview_kind(name) else { return Ok(None) };
        let is_set = name.starts_with("set");
        let off = self.to_num(&arg(args, 0))?;
        let little = arg(args, if is_set { 2 } else { 1 }).truthy();
        let len = this.own("byteLength").and_then(|v| if let V::Num(n) = v { Some(n as usize) } else { None }).unwrap_or(0);
        if !off.is_finite() || off < 0.0 || off as usize + size > len {
            return throw(self, "RangeError", "Offset is outside the bounds of the DataView").map(Some);
        }
        let off = off as usize;
        let base = match this.own("byteOffset") {
            Some(V::Num(n)) => n as usize,
            _ => 0,
        };
        let Some(V::Obj(store)) = this.own("buffer").and_then(|b| b.own("%abytes")) else {
            return self.type_error("DataView has no buffer");
        };
        if is_set {
            let n = self.to_num(&arg(args, 1))?;
            // the value's bits, big-endian, as the setter stores them
            let bits: u64 = if float {
                if size == 4 { u64::from((n as f32).to_bits()) } else { n.to_bits() }
            } else {
                let m = 2f64.powi(8 * size as i32);
                if n.is_finite() { n.trunc().rem_euclid(m) as u64 } else { 0 }
            };
            let be = bits.to_be_bytes();
            let mut out = be[8 - size..].to_vec();
            if little {
                out.reverse();
            }
            if let Kind::Array(items) = &mut *store.kind.borrow_mut() {
                for (i, b) in out.into_iter().enumerate() {
                    if let Some(slot) = items.get_mut(base + off + i) {
                        *slot = V::Num(f64::from(b));
                    }
                }
            }
            return Ok(Some(V::Undef));
        }
        let mut raw: Vec<u8> = match &*store.kind.borrow() {
            Kind::Array(items) => items[base + off..base + off + size]
                .iter()
                .map(|v| if let V::Num(n) = v { *n as u8 } else { 0 })
                .collect(),
            _ => vec![0; size],
        };
        if little {
            raw.reverse();
        }
        let mut be = [0u8; 8];
        be[8 - size..].copy_from_slice(&raw);
        let u = u64::from_be_bytes(be);
        let n = if float {
            if size == 4 { f64::from(f32::from_bits(u as u32)) } else { f64::from_bits(u) }
        } else if signed && u >= 1u64 << (8 * size - 1) {
            u as f64 - 2f64.powi(8 * size as i32)
        } else {
            u as f64
        };
        Ok(Some(V::Num(n)))
    }

    /// `new EventTarget()`: listeners kept on the object, dispatched synchronously.
    pub(super) fn construct_event_target(&mut self) -> V {
        V::object(vec![("%et", V::Bool(true))])
    }

    /// `addEventListener(type, fn, { once })`, `removeEventListener`, `dispatchEvent(event)` on an `EventTarget`.
    pub(super) fn event_target_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let listeners = |t: &V| t.own("%ls").and_then(|a| a.array_items()).unwrap_or_default();
        match name {
            "addEventListener" => {
                let ty = self.to_str(&arg(args, 0))?;
                let f = arg(args, 1);
                if f.is_nullish() {
                    return Ok(Some(V::Undef));
                }
                let once = matches!(args.get(2), Some(o @ V::Obj(_)) if o.own("once").is_some_and(|v| v.truthy()));
                let mut ls = listeners(this);
                let same = |l: &V| {
                    let v = l.array_items().unwrap_or_default();
                    matches!(v.first(), Some(V::Str(t)) if **t == *ty) && v.get(1).is_some_and(|g| strict_eq(g, &f))
                };
                if !ls.iter().any(same) {
                    ls.push(V::array(vec![V::str(&ty), f, V::Bool(once)]));
                    this.set_own("%ls", V::array(ls));
                }
                Ok(Some(V::Undef))
            }
            "removeEventListener" => {
                let ty = self.to_str(&arg(args, 0))?;
                let f = arg(args, 1);
                let ls: Vec<V> = listeners(this)
                    .into_iter()
                    .filter(|l| {
                        let v = l.array_items().unwrap_or_default();
                        !(matches!(v.first(), Some(V::Str(t)) if **t == *ty) && v.get(1).is_some_and(|g| strict_eq(g, &f)))
                    })
                    .collect();
                this.set_own("%ls", V::array(ls));
                Ok(Some(V::Undef))
            }
            "dispatchEvent" => {
                let ev = arg(args, 0);
                let ty = match ev.own("type") {
                    Some(V::Str(s)) => s.to_string(),
                    _ => return self.type_error("Failed to execute 'dispatchEvent': parameter 1 is not of type 'Event'.").map(Some),
                };
                ev.set_own("target", this.clone());
                ev.set_own("currentTarget", this.clone());
                let mut ls = listeners(this);
                let hits: Vec<V> = ls
                    .iter()
                    .filter(|l| matches!(l.array_items().unwrap_or_default().first(), Some(V::Str(t)) if **t == *ty))
                    .cloned()
                    .collect();
                // `once` listeners are removed before they run, as the spec does
                ls.retain(|l| {
                    let v = l.array_items().unwrap_or_default();
                    !(matches!(v.first(), Some(V::Str(t)) if **t == *ty) && v.get(2).is_some_and(|o| o.truthy()))
                });
                this.set_own("%ls", V::array(ls));
                for l in hits {
                    let f = l.array_items().and_then(|v| v.get(1).cloned()).unwrap_or(V::Undef);
                    if let Err(Ctl::Throw(e)) = self.call(&f, this.clone(), vec![ev.clone()]) {
                        self.report_uncaught(&e);
                    }
                }
                Ok(Some(V::Bool(!ev.own("defaultPrevented").is_some_and(|v| v.truthy()))))
            }
            _ => Ok(None),
        }
    }

    /// `new DOMException(message?, name?)`: an error whose name is `name` (default `Error`).
    pub(super) fn construct_dom_exception(&mut self, args: &[V]) -> R {
        let msg = match args.first() {
            Some(v) if !matches!(v, V::Undef) => self.to_str(v)?,
            _ => String::new(),
        };
        let name = match args.get(1) {
            Some(v) if !matches!(v, V::Undef) => self.to_str(v)?,
            _ => "Error".to_string(),
        };
        let e = self.make_error(&name, &msg);
        e.set_own("%domexc", V::Bool(true));
        Ok(e)
    }
}
