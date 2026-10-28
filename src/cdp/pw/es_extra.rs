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
