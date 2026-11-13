//! Conversions and operators of the evaluator: `ToNumber`, `ToString`, the binary operators, loose equality, iteration.

use super::eval::*;
use super::value::*;
use std::rc::Rc;

impl<'a> Interp<'a> {
    pub(super) fn to_num(&mut self, v: &V) -> R<f64> {
        Ok(match v {
            V::Undef => f64::NAN,
            V::Null => 0.0,
            V::Bool(b) => f64::from(u8::from(*b)),
            V::Num(n) => *n,
            V::BigInt(_) => return self.type_error("Cannot convert a BigInt value to a number"),
            V::Str(s) => to_number_str(s),
            // ToNumber of a Symbol is a TypeError
            V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Symbol(..)) => {
                return self.type_error("Cannot convert a Symbol value to a number")
            }
            V::Obj(_) => {
                let p = self.to_primitive(v, "number")?;
                if matches!(p, V::Obj(_)) {
                    f64::NAN
                } else {
                    self.to_num(&p)?
                }
            }
        })
    }

    pub(super) fn to_str(&mut self, v: &V) -> R<String> {
        Ok(match v {
            V::Undef => "undefined".into(),
            V::Null => "null".into(),
            V::Bool(b) => b.to_string(),
            V::Num(n) => num_to_string(*n),
            V::BigInt(b) => b.to_string(),
            V::Str(s) => s.to_string(),
            V::Obj(o) => {
                if let Some(r) = self.user_to_primitive(v, "string")? {
                    return self.to_str(&r);
                }
                enum K {
                    Arr(Vec<V>),
                    Err,
                    Host(Host),
                    Func(Rc<str>),
                    Native(String),
                    Sym(Rc<str>),
                    Other,
                }
                let k = match &*o.kind.borrow() {
                    Kind::Array(a) => K::Arr(a.clone()),
                    Kind::Error => K::Err,
                    Kind::Host(h) => K::Host(h.clone()),
                    Kind::Func(c) => K::Func(super::intrinsics::function_source(o, &c.def.source)),
                    Kind::Bound(_, n) => K::Native(format!("function {n}() {{ [native code] }}")),
                    Kind::BoundFn(..) => K::Native("function () { [native code] }".into()),
                    Kind::Symbol(_, d) => K::Sym(d.clone()),
                    _ => K::Other,
                };
                match k {
                    K::Arr(items) => {
                        // an array that contains itself joins as nothing there; nesting is bounded
                        let me = Rc::as_ptr(o);
                        if self.join_stack.contains(&me) {
                            return Ok(String::new());
                        }
                        self.nest_enter()?;
                        self.join_stack.push(me);
                        let mut parts = Vec::new();
                        let mut failed = None;
                        for i in &items {
                            if i.is_nullish() {
                                parts.push(String::new());
                                continue;
                            }
                            match self.to_str(i) {
                                Ok(s) => parts.push(s),
                                Err(e) => {
                                    failed = Some(e);
                                    break;
                                }
                            }
                        }
                        self.join_stack.pop();
                        self.nest_leave();
                        if let Some(e) = failed {
                            return Err(e);
                        }
                        parts.join(",")
                    }
                    K::Err => {
                        let name = v
                            .own("name")
                            .map(|n| self.to_str(&n))
                            .transpose()?
                            .unwrap_or_default();
                        let msg = v
                            .own("message")
                            .map(|n| self.to_str(&n))
                            .transpose()?
                            .unwrap_or_default();
                        if msg.is_empty() {
                            name
                        } else {
                            format!("{name}: {msg}")
                        }
                    }
                    K::Host(h) => self.host_to_string(&h),
                    K::Func(src) => src.to_string(),
                    K::Native(s) => s,
                    K::Sym(d) => format!("Symbol({d})"),
                    K::Other => {
                        if let Some(V::Str(s)) = v.own("%cssval") {
                            return Ok(s.to_string());
                        }
                        if v.own("%usp").is_some() {
                            let mut ser = url::form_urlencoded::Serializer::new(String::new());
                            for p in v
                                .own("%usp")
                                .and_then(|a| a.array_items())
                                .unwrap_or_default()
                            {
                                let it = p.array_items().unwrap_or_default();
                                let s = |x: Option<&V>| {
                                    if let Some(V::Str(s)) = x {
                                        s.to_string()
                                    } else {
                                        String::new()
                                    }
                                };
                                ser.append_pair(&s(it.first()), &s(it.get(1)));
                            }
                            return Ok(ser.finish());
                        }
                        let p = self.to_primitive(v, "string")?;
                        if matches!(p, V::Obj(_)) {
                            "[object Object]".into()
                        } else {
                            self.to_str(&p)?
                        }
                    }
                }
            }
        })
    }

    pub(super) fn binary(&mut self, op: &str, a: &V, b: &V) -> R {
        Ok(match op {
            "+" => {
                let (a, b) = (
                    &self.to_primitive(a, "default")?,
                    &self.to_primitive(b, "default")?,
                );
                let strish = |v: &V| matches!(v, V::Str(_) | V::Obj(_));
                if strish(a) || strish(b) {
                    let (x, y) = (self.to_str(a)?, self.to_str(b)?);
                    self.check_string_len(x.len() + y.len())?;
                    V::str(&(x + &y))
                } else {
                    self.numeric_binary("+", a, b)?
                }
            }
            "-" | "*" | "/" | "%" | "**" | "&" | "|" | "^" | "<<" | ">>" | ">>>" => {
                self.numeric_binary(op, a, b)?
            }
            "===" => V::Bool(strict_eq(a, b)),
            "!==" => V::Bool(!strict_eq(a, b)),
            "==" => V::Bool(self.loose_eq(a, b)?),
            "!=" => V::Bool(!self.loose_eq(a, b)?),
            "<" | ">" | "<=" | ">=" => {
                let (a, b) = (
                    &self.to_primitive(a, "number")?,
                    &self.to_primitive(b, "number")?,
                );
                if let (V::Str(x), V::Str(y)) = (a, b) {
                    V::Bool(match op {
                        "<" => x < y,
                        ">" => x > y,
                        "<=" => x <= y,
                        _ => x >= y,
                    })
                } else {
                    let ord = self.compare_numeric(a, b)?;
                    V::Bool(match (op, ord) {
                        (_, None) => false,
                        ("<", Some(o)) => o.is_lt(),
                        (">", Some(o)) => o.is_gt(),
                        ("<=", Some(o)) => o.is_le(),
                        (_, Some(o)) => o.is_ge(),
                    })
                }
            }
            "instanceof" => V::Bool(self.instanceof_op(a, b)?),
            "in" => {
                let _key = self.to_str(a)?;
                let key = self.to_prop_key(a)?;
                if let V::Obj(o) = b {
                    let proxy = match &*o.kind.borrow() {
                        Kind::Proxy(t, h) => Some((t.clone(), h.clone())),
                        _ => None,
                    };
                    if let Some((t, h)) = proxy {
                        let trap = self.get_member(&h, "has")?;
                        if trap.is_function() {
                            let k = if let Some(rest) = key.strip_prefix("@@") {
                                self.symbol_for_key(rest)
                            } else {
                                V::str(&key)
                            };
                            let r = self.call(&trap, h, vec![t, k])?;
                            return Ok(V::Bool(r.truthy()));
                        }
                        return self.binary("in", a, &t);
                    }
                }
                V::Bool(match b {
                    V::Obj(_) => {
                        self.has_own(b, &key)
                            || self.find_prop(b, &key).is_some()
                            || b.array_items()
                                .is_some_and(|i| key.parse::<usize>().is_ok_and(|n| n < i.len()))
                            // a generator's `next`, `return`, `throw` and iterator method live on its prototype
                            || (b.own("%coro").is_some() && self.coro_obj_get(b, &key).is_some())
                            // host objects answer for their computed properties; the rest only for their own chain
                            || (b.host_kind().is_some() && !matches!(self.get_member(b, &key)?, V::Undef))
                    }
                    _ => return self.type_error("Cannot use 'in' operator on a primitive"),
                })
            }
            _ => return Err(Ctl::Unsupported(format!("operator {op}"))),
        })
    }

    fn loose_eq(&mut self, a: &V, b: &V) -> R<bool> {
        Ok(match (a, b) {
            (V::Undef | V::Null, V::Undef | V::Null) => true,
            (V::Undef | V::Null, _) | (_, V::Undef | V::Null) => false,
            (V::Obj(_), V::Obj(_)) => strict_eq(a, b),
            (V::Str(_), V::Str(_)) => strict_eq(a, b),
            (V::Obj(_), _) | (_, V::Obj(_)) => {
                let (x, y) = (
                    self.to_primitive(a, "default")?,
                    self.to_primitive(b, "default")?,
                );
                if matches!(x, V::Obj(_)) || matches!(y, V::Obj(_)) {
                    return Ok(strict_eq(&x, &y));
                }
                return self.loose_eq(&x, &y);
            }
            (V::BigInt(_), _) | (_, V::BigInt(_)) => self.bigint_loose_eq(a, b),
            _ => self.to_num(a)? == self.to_num(b)?,
        })
    }

    pub(super) fn own_entries(&mut self, v: &V) -> Vec<(String, V)> {
        self.enumerable_entries(v)
    }

    /// The values `for...of` / spread / destructuring iterate.
    pub(super) fn iterate(&mut self, v: &V) -> R<Vec<V>> {
        match v {
            V::Str(s) => Ok(s.chars().map(|c| V::str(&c.to_string())).collect()),
            V::Obj(o) => {
                enum It {
                    List(Vec<V>),
                    Pairs(Vec<(V, V)>),
                    Host(Host),
                    No,
                }
                let it = match &*o.kind.borrow() {
                    Kind::Array(a) | Kind::Set(a) => It::List(a.clone()),
                    Kind::Typed(t) => It::List(t.items()),
                    Kind::Map(m) => It::Pairs(m.clone()),
                    Kind::Host(h) => It::Host(h.clone()),
                    Kind::Proxy(t, _) if t.is_array() => {
                        It::List(t.array_items().unwrap_or_default())
                    }
                    _ => It::No,
                };
                match it {
                    It::List(l) => Ok(l),
                    It::Pairs(p) => Ok(p.into_iter().map(|(k, x)| V::array(vec![k, x])).collect()),
                    It::Host(h) => self.host_iterate(&h),
                    It::No => {
                        // a FormData iterates its [name, value] entries
                        if let Some(items) = v.own("%fd").and_then(|i| i.array_items()) {
                            return Ok(items);
                        }
                        if super::generators::coro_of(v).is_some_and(|c| c.kind == super::coro::CoKind::Generator) {
                            return self.gen_collect(v);
                        }
                        if let Some(items) = v.own("%gen_items").and_then(|i| i.array_items()) {
                            // the rest of a materialized iterator: what `next()` has not handed out yet
                            let pos = match v.own("%gen_pos") {
                                Some(V::Num(n)) => (n as usize).min(items.len()),
                                _ => 0,
                            };
                            v.set_own("%gen_pos", V::Num(items.len() as f64));
                            return Ok(items.into_iter().skip(pos).collect());
                        }
                        self.iterate_protocol(v)
                    }
                }
            }
            _ => self.type_error("value is not iterable"),
        }
    }
}

/// The arithmetic and comparisons on two numbers, which need no conversion. `None` for an operator that does.
#[inline]
pub(super) fn num_binop(op: &str, x: f64, y: f64) -> Option<V> {
    Some(match op.as_bytes() {
        b"+" => V::Num(x + y),
        b"-" => V::Num(x - y),
        b"*" => V::Num(x * y),
        b"/" => V::Num(x / y),
        b"<" => V::Bool(x < y),
        b">" => V::Bool(x > y),
        b"<=" => V::Bool(x <= y),
        b">=" => V::Bool(x >= y),
        b"===" | b"==" => V::Bool(x == y),
        b"!==" | b"!=" => V::Bool(x != y),
        _ => return None,
    })
}

/// An own data property of a plain object, if `v` is one that has it (accessors are the slow path's business).
#[inline]
pub(super) fn plain_own(v: &V, name: &str) -> Option<V> {
    let V::Obj(o) = v else { return None };
    if !matches!(&*o.kind.borrow(), Kind::Plain) || !o.accessors.borrow().is_empty() {
        return None;
    }
    o.get_own(name)
}
