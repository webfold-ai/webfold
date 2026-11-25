//! Standard-library surface of the interpreted JavaScript subset (part 2): numbers, strings,
//! regular expressions, arrays, `Set`, `Map`, `Math`, `JSON`, `Object`, ... as methods of the
//! interpreter.

use super::eval::*;
use super::host::arg;
use super::value::*;
use std::rc::Rc;

fn index_arg(n: f64, len: usize) -> usize {
    if n.is_nan() {
        return 0;
    }
    let len_f = len as f64;
    let v = if n < 0.0 {
        (len_f + n).max(0.0)
    } else {
        n.min(len_f)
    };
    v as usize
}

impl Interp<'_> {
    pub(super) fn number_method(&mut self, n: f64, name: &str, args: &[V]) -> R<Option<V>> {
        if let Some(v) = self.number_extra_method(n, name, args)? {
            return Ok(Some(v));
        }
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

    pub(super) fn string_method(&mut self, s: &Rc<str>, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        let chars: Vec<char> = s.chars().collect();
        let sarg = |me: &mut Self, v: &V| me.to_str(v);
        Ok(Some(match name {
            "toString" | "valueOf" | "toJSON" => V::Str(s.clone()),
            "charAt" => {
                let i = self.to_num(&a0)?;
                V::str(
                    &chars
                        .get(i.max(0.0) as usize)
                        .map(char::to_string)
                        .unwrap_or_default(),
                )
            }
            "charCodeAt" | "codePointAt" => {
                let i = self.to_num(&a0)?;
                chars
                    .get(i.max(0.0) as usize)
                    .map_or(V::Num(f64::NAN), |c| V::Num(f64::from(*c as u32)))
            }
            "at" => {
                let i = self.to_num(&a0)?;
                let idx = if i < 0.0 { chars.len() as f64 + i } else { i };
                chars
                    .get(idx.max(0.0) as usize)
                    .map_or(V::Undef, |c| V::str(&c.to_string()))
            }
            "concat" => {
                let mut out = s.to_string();
                for a in args {
                    out.push_str(&sarg(self, a)?);
                }
                V::str(&out)
            }
            "startsWith" => {
                let needle = sarg(self, &a0)?;
                let pos = match args.get(1) {
                    Some(v) if !matches!(v, V::Undef) => {
                        let p = self.to_num(v)?;
                        if p.is_nan() {
                            0
                        } else {
                            p.clamp(0.0, chars.len() as f64) as usize
                        }
                    }
                    _ => 0,
                };
                let tail: String = chars[pos..].iter().collect();
                V::Bool(tail.starts_with(&needle))
            }
            "endsWith" => V::Bool(s.ends_with(&sarg(self, &a0)?)),
            "includes" => V::Bool(s.contains(&sarg(self, &a0)?)),
            "indexOf" => {
                let needle = sarg(self, &a0)?;
                V::Num(
                    s.find(&needle)
                        .map_or(-1.0, |b| s[..b].chars().count() as f64),
                )
            }
            "lastIndexOf" => {
                let needle = sarg(self, &a0)?;
                V::Num(
                    s.rfind(&needle)
                        .map_or(-1.0, |b| s[..b].chars().count() as f64),
                )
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
                    let clamp = |n: f64| {
                        if n.is_nan() {
                            0
                        } else {
                            (n.max(0.0) as usize).min(len)
                        }
                    };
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
                V::str(&if start < end {
                    chars[start..end].iter().collect::<String>()
                } else {
                    String::new()
                })
            }
            "split" => {
                let parts: Vec<String> = match &a0 {
                    V::Undef => vec![s.to_string()],
                    V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Regex(..)) => {
                        let limit = match args.get(1) {
                            Some(l) if !matches!(l, V::Undef) => Some(self.to_num(l)? as usize),
                            _ => None,
                        };
                        return self.regex_split(s, &a0, limit).map(Some);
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
            "repeat" => {
                let n = self.to_num(&a0)?;
                if !n.is_finite() || n < 0.0 {
                    return throw(self, "RangeError", "Invalid count value").map(Some);
                }
                if n > 0.0
                    && (n as usize).saturating_mul(chars.len()) > super::builtins::MAX_STRING_LEN
                {
                    return throw(self, "RangeError", "Invalid string length").map(Some);
                }
                V::str(&s.repeat(n as usize))
            }
            "padStart" | "padEnd" => {
                let target = self.to_num(&a0)?.max(0.0);
                if target > super::builtins::MAX_STRING_LEN as f64 {
                    return throw(self, "RangeError", "Invalid string length").map(Some);
                }
                let target = target as usize;
                let fill = match args.get(1) {
                    Some(f) => self.to_str(f)?,
                    None => " ".into(),
                };
                let cur = chars.len();
                if target <= cur || fill.is_empty() {
                    V::Str(s.clone())
                } else {
                    let pad: String = fill.chars().cycle().take(target - cur).collect();
                    V::str(&if name == "padStart" {
                        format!("{pad}{s}")
                    } else {
                        format!("{s}{pad}")
                    })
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
            "normalize" => {
                let form = match args.first() {
                    Some(f) if !matches!(f, V::Undef) => self.to_str(f)?,
                    _ => "NFC".into(),
                };
                V::str(&Self::normalize_str(s, &form))
            }
            "isWellFormed" => V::Bool(true),
            "toLocaleString" => V::Str(s.clone()),
            "trimLeft" => V::str(s.trim_start()),
            "trimRight" => V::str(s.trim_end()),
            "replace" | "replaceAll" => {
                return self.string_replace(s, name == "replaceAll", args).map(Some)
            }
            "match" | "matchAll" | "search" => return self.string_match(s, name, &a0),
            _ => return Ok(None),
        }))
    }

    pub(super) fn array_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let items = this.array_items().unwrap_or_default();
        let a0 = arg(args, 0);
        let cb = |me: &mut Self, f: &V, i: usize, x: &V| -> R {
            me.call(f, V::Undef, vec![x.clone(), V::Num(i as f64), this.clone()])
        };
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
                V::array(if st < en {
                    items[st..en].to_vec()
                } else {
                    Vec::new()
                })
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
                    parts.push(if x.is_nullish() {
                        String::new()
                    } else {
                        self.to_str(x)?
                    });
                }
                V::str(&parts.join(&sep))
            }
            "toString" => V::str(&self.to_str(this)?),
            "indexOf" => V::Num(
                items
                    .iter()
                    .position(|x| strict_eq(x, &a0))
                    .map_or(-1.0, |i| i as f64),
            ),
            "lastIndexOf" => V::Num(
                items
                    .iter()
                    .rposition(|x| strict_eq(x, &a0))
                    .map_or(-1.0, |i| i as f64),
            ),
            "includes" => V::Bool(items.iter().any(|x| same_value_zero(x, &a0))),
            // an HTMLCollection: `item(i)` and `namedItem(name)` (by `id`, else `name`)
            "item" if this.is_collection() => {
                let i = self.to_num(&a0)?;
                if i < 0.0 {
                    V::Null
                } else {
                    items.get(i as usize).cloned().unwrap_or(V::Null)
                }
            }
            "namedItem" if this.is_collection() => {
                let key = self.to_str(&a0)?;
                let named = |me: &Self, x: &V| {
                    x.element().is_some_and(|i| {
                        me.attr(i, "id").as_deref() == Some(key.as_str())
                            || me.attr(i, "name").as_deref() == Some(key.as_str())
                    })
                };
                items
                    .iter()
                    .find(|x| named(self, x))
                    .cloned()
                    .unwrap_or(V::Null)
            }
            "at" => {
                let i = self.to_num(&a0)?;
                let idx = if i < 0.0 { items.len() as f64 + i } else { i };
                items
                    .get(idx.max(0.0) as usize)
                    .cloned()
                    .unwrap_or(V::Undef)
            }
            "keys" => Self::items_iterator((0..items.len()).map(|i| V::Num(i as f64)).collect()),
            "values" => Self::items_iterator(items),
            "entries" => Self::items_iterator(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(i, x)| V::array(vec![V::Num(i as f64), x]))
                    .collect(),
            ),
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
                let order: Vec<usize> = if name == "findLast" {
                    (0..items.len()).rev().collect()
                } else {
                    (0..items.len()).collect()
                };
                for i in order {
                    if cb(self, &a0, i, &items[i])?.truthy() {
                        return Ok(Some(if name == "findIndex" {
                            V::Num(i as f64)
                        } else {
                            items[i].clone()
                        }));
                    }
                }
                if name == "findIndex" {
                    V::Num(-1.0)
                } else {
                    V::Undef
                }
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
                        None => {
                            return self
                                .type_error("Reduce of empty array with no initial value")
                                .map(Some)
                        }
                    },
                };
                for (i, x) in iter {
                    acc = self.call(
                        &a0,
                        V::Undef,
                        vec![acc, x.clone(), V::Num(i as f64), this.clone()],
                    )?;
                }
                acc
            }
            "flat" => {
                // `flat(depth)`: the depth is 1 unless given; `Infinity` flattens everything. The walk keeps its own
                // stack (no native recursion), so a deeply nested or self-containing array is a RangeError, not a crash.
                let depth = match args.first() {
                    None | Some(V::Undef) => 1.0,
                    Some(v) => {
                        let n = self.to_num(v)?;
                        if n.is_nan() {
                            0.0
                        } else {
                            n
                        }
                    }
                };
                let mut out = Vec::new();
                let mut path: Vec<std::vec::IntoIter<V>> = vec![items.into_iter()];
                while let Some(top) = path.last_mut() {
                    let Some(x) = top.next() else {
                        path.pop();
                        continue;
                    };
                    let level = (path.len() - 1) as f64;
                    match x.array_items().filter(|_| x.is_array() && level < depth) {
                        Some(inner) => {
                            if path.len() > MAX_NEST || super::stack::low() {
                                return throw(
                                    self,
                                    "RangeError",
                                    "Maximum call stack size exceeded",
                                );
                            }
                            path.push(inner.into_iter());
                        }
                        None => {
                            out.push(x);
                            self.array_len(out.len() as f64)?;
                        }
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
                            match self.call(
                                &a0,
                                V::Undef,
                                vec![sorted[j - 1].clone(), sorted[j].clone()],
                            ) {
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
            _ => return self.array_extra(this, &items, name, args),
        }))
    }

    pub(super) fn set_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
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
            "entries" => V::array(
                snapshot
                    .into_iter()
                    .map(|x| V::array(vec![x.clone(), x]))
                    .collect(),
            ),
            "forEach" => {
                for x in snapshot {
                    self.call(&a0, V::Undef, vec![x.clone(), x, this.clone()])?;
                }
                V::Undef
            }
            _ => return self.set_extra(this, &snapshot, name, &a0),
        }))
    }

    pub(super) fn map_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        let V::Obj(o) = this else { return Ok(None) };
        let snapshot = match &*o.kind.borrow() {
            Kind::Map(a) => a.clone(),
            _ => return Ok(None),
        };
        Ok(Some(match name {
            "has" => V::Bool(snapshot.iter().any(|(k, _)| same_value_zero(k, &a0))),
            "get" => snapshot
                .iter()
                .find(|(k, _)| same_value_zero(k, &a0))
                .map_or(V::Undef, |(_, v)| v.clone()),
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
            "entries" => V::array(
                snapshot
                    .into_iter()
                    .map(|(k, v)| V::array(vec![k, v]))
                    .collect(),
            ),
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
        if g == "Object" {
            if let Some(v) = self.object_static(name, args)? {
                return Ok(Some(v));
            }
        }
        if g == "Symbol" {
            return self.symbol_static(name, args);
        }
        if g == "BigInt" {
            return self.bigint_static(name, args);
        }
        if g == "JSON" {
            return self.json_static(name, args);
        }
        if super::webobjs::TYPED.contains(&g) {
            return self.typed_static(g, name, args);
        }
        if g == "ArrayBuffer" && name == "isView" {
            return Ok(Some(V::Bool(self.is_view_static(&arg(args, 0)))));
        }
        if g == "indexedDB" {
            return self.idb_factory(name, args);
        }
        if g == "IDBKeyRange" {
            return self.idb_range_static(name, args);
        }
        if g == "customElements" {
            return self.custom_elements_static(name, args);
        }
        if g == "crypto" {
            return self.crypto_static(name, args);
        }
        if g == "AbortSignal" {
            return self.abort_signal_static(name, args);
        }
        if g == "CSS" {
            return self.css_static(name, args);
        }
        if g == "Intl" {
            return self.intl_static(name, args);
        }
        if g == "Math" {
            return self.math_static(name, args);
        }
        if g == "Reflect" {
            return self.reflect_static(name, args);
        }
        if g == "String" && matches!(name, "fromCodePoint" | "raw") {
            return self.string_static(name, args);
        }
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
                    "max" => nums.iter().copied().fold(f64::NEG_INFINITY, |a, b| {
                        if a.is_nan() || b.is_nan() {
                            f64::NAN
                        } else {
                            a.max(b)
                        }
                    }),
                    "min" => nums.iter().copied().fold(f64::INFINITY, |a, b| {
                        if a.is_nan() || b.is_nan() {
                            f64::NAN
                        } else {
                            a.min(b)
                        }
                    }),
                    "floor" => x.floor(),
                    "ceil" => x.ceil(),
                    "round" => (x + 0.5).floor(),
                    "trunc" => x.trunc(),
                    "abs" => x.abs(),
                    "sqrt" => x.sqrt(),
                    "pow" => x.powf(nums.get(1).copied().unwrap_or(f64::NAN)),
                    "sign" => {
                        if x > 0.0 {
                            1.0
                        } else if x < 0.0 {
                            -1.0
                        } else {
                            x
                        }
                    }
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
            ("Object", "keys") => V::array(
                self.own_entries(&a0)
                    .into_iter()
                    .map(|(k, _)| V::str(&k))
                    .collect(),
            ),
            ("Object", "values") => {
                V::array(self.own_entries(&a0).into_iter().map(|(_, v)| v).collect())
            }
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
            ("Array", "fromAsync") => {
                // a promise for the array: written in the language it describes (awaits each item, and each mapped value)
                const SRC: &str = "(async function(items,mapFn,thisArg){if(mapFn!==undefined&&typeof mapFn!=='function')throw new TypeError(String(mapFn)+' is not a function');const out=[];let i=0;const isAsync=items!=null&&typeof items[Symbol.asyncIterator]==='function';if(items!=null&&(isAsync||typeof items[Symbol.iterator]==='function')){for await(const v of items){out.push(mapFn?await mapFn.call(thisArg,v,i):v);i++}}else{const o=Object(items);const n=Math.min(Math.max(Math.trunc(Number(o.length))||0,0),9007199254740991);for(;i<n;i++){const v=await o[i];out.push(mapFn?await mapFn.call(thisArg,v,i):v)}}return out})";
                let f = self.eval_source(SRC)?;
                self.call(&f, V::Undef, args.to_vec())?
            }
            ("Array", "from") => {
                // anything with an `@@iterator` (a generator, a user iterable) is iterated, not read as an array-like
                let iterable = matches!(&a0, V::Obj(_))
                    && !a0.is_array()
                    && self
                        .get_member(&a0, super::objects::SYM_ITERATOR)
                        .is_ok_and(|f| f.is_function());
                let items = match &a0 {
                    V::Obj(_)
                        if !iterable
                            && !a0.is_array()
                            && a0.host_kind().is_none()
                            && super::typed_array::typed_view(&a0).is_none()
                            && a0.own("%gen_items").is_none()
                            && !matches!(&a0, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Set(_) | Kind::Map(_))) =>
                    {
                        // array-likes: {length: n}
                        match a0.own("length") {
                            Some(V::Num(n)) => vec![V::Undef; self.array_len(n)?],
                            _ => Vec::new(),
                        }
                    }
                    _ => self.iterate(&a0)?,
                };
                match args.get(1).filter(|f| f.is_function()) {
                    Some(f) => {
                        let mut out = Vec::new();
                        for (i, x) in items.into_iter().enumerate() {
                            out.push(self.call(f, arg(args, 2), vec![x, V::Num(i as f64)])?);
                        }
                        V::array(out)
                    }
                    None => V::array(items),
                }
            }
            ("Array", "of") => V::array(args.to_vec()),
            ("Number", "isFinite") => V::Bool(matches!(a0, V::Num(n) if n.is_finite())),
            ("Number", "isSafeInteger") => V::Bool(
                matches!(a0, V::Num(n) if n.is_finite() && n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0),
            ),
            ("Number", "isInteger") => {
                V::Bool(matches!(a0, V::Num(n) if n.is_finite() && n.fract() == 0.0))
            }
            ("Number", "isNaN") => V::Bool(matches!(a0, V::Num(n) if n.is_nan())),
            ("Number", "parseFloat") | ("Number", "parseInt") => {
                return self
                    .call_global(&format!("{}{}", &name[..1], &name[1..]), args.to_vec())
                    .map(Some)
            }
            ("String", "fromCharCode") => {
                let mut s = String::new();
                for a in args {
                    s.push(char::from_u32(self.to_num(a)? as u32).unwrap_or('\u{fffd}'));
                }
                V::str(&s)
            }
            ("Date", "now") => {
                self.w().clock_reads += 1;
                V::Num(self.wall_ms().floor())
            }
            ("Date", "parse" | "UTC") => match self.date_static(name, args)? {
                Some(v) => v,
                None => return Ok(None),
            },
            ("Promise", "resolve") => self.promise_resolved(a0),
            ("Promise", "withResolvers") => self.promise_with_resolvers(),
            ("Promise", "try") => {
                match self.call(&a0, V::Undef, args.iter().skip(1).cloned().collect()) {
                    Ok(v) => self.promise_resolved(v),
                    Err(Ctl::Throw(e)) => self.promise_rejected(e),
                    Err(c) => return Err(c),
                }
            }
            ("Object", "groupBy") => self.group_by(false, &a0, &arg(args, 1))?,
            ("Map", "groupBy") => self.group_by(true, &a0, &arg(args, 1))?,
            ("Promise", "reject") => self.promise_rejected(a0),
            ("Promise", "all" | "allSettled" | "race" | "any") => {
                self.promise_combinator(name, &a0)?
            }
            _ => return Ok(None),
        }))
    }

    pub(super) fn json_stringify(&mut self, v: &V, depth: &mut usize) -> R<Option<String>> {
        *depth += 1;
        if *depth > 60 {
            return throw(self, "TypeError", "Converting circular structure to JSON");
        }
        let out = match v {
            V::Undef => None,
            V::Null => Some("null".to_string()),
            V::Bool(b) => Some(b.to_string()),
            V::Num(n) => Some(if n.is_finite() {
                num_to_string(*n)
            } else {
                "null".into()
            }),
            V::Str(s) => Some(serde_json::to_string(&**s).unwrap_or_else(|_| "\"\"".into())),
            V::BigInt(_) => {
                return throw(self, "TypeError", "Do not know how to serialize a BigInt")
            }
            V::Obj(_) if v.is_function() => None,
            V::Obj(_) => {
                if let Some(items) = v.array_items() {
                    let mut parts = Vec::new();
                    for x in &items {
                        parts.push(
                            self.json_stringify(x, depth)?
                                .unwrap_or_else(|| "null".into()),
                        );
                    }
                    Some(format!("[{}]", parts.join(",")))
                } else if v.host_kind().is_some() {
                    Some("{}".to_string())
                } else {
                    let mut parts = Vec::new();
                    for (k, x) in self.own_entries(v) {
                        if let Some(s) = self.json_stringify(&x, depth)? {
                            parts.push(format!(
                                "{}:{s}",
                                serde_json::to_string(&k).unwrap_or_default()
                            ));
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

pub(super) fn parse_int(s: &str, radix: u32) -> f64 {
    let t = s.trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let (radix, t) = if (radix == 16 || radix == 10) && (t.starts_with("0x") || t.starts_with("0X"))
    {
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
    if neg {
        -n
    } else {
        n
    }
}

pub(super) fn parse_float(s: &str) -> f64 {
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
