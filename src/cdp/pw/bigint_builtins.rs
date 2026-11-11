//! The `BigInt` global, its statics and prototype methods, and the BigInt cases of `Number()` and `Object()`.

use super::bigint::BigInt;
use super::eval::{throw, Ctl, Interp, R};
use super::host::arg;
use super::value::{num_to_string, Kind, V};
use std::rc::Rc;

impl Interp<'_> {
    /// `BigInt(value)`: a Number must be an integer (RangeError otherwise); other values go through ToBigInt.
    pub(super) fn bigint_call(&mut self, args: &[V]) -> R {
        let prim = self.to_primitive(&arg(args, 0), "number")?;
        if let V::Num(n) = prim {
            return match BigInt::from_f64(n) {
                Some(b) => Ok(V::BigInt(Rc::new(b))),
                None => throw(
                    self,
                    "RangeError",
                    &format!("The number {} cannot be converted to a BigInt because it is not an integer", num_to_string(n)),
                ),
            };
        }
        Ok(V::BigInt(Rc::new(self.to_bigint(&prim)?)))
    }

    /// ToBigInt: a BigInt, a boolean (0 or 1), or a string holding an integer literal. Numbers, undefined
    /// and null are TypeErrors; a string that is not an integer is a SyntaxError.
    pub(super) fn to_bigint(&mut self, v: &V) -> R<BigInt> {
        let prim = self.to_primitive(v, "number")?;
        match &prim {
            V::BigInt(b) => Ok((**b).clone()),
            V::Bool(t) => Ok(BigInt::from_i64(i64::from(*t))),
            V::Str(s) => match BigInt::parse_js_literal(s) {
                Ok(b) => Ok(b),
                Err(_) => throw(self, "SyntaxError", &format!("Cannot convert {s} to a BigInt")),
            },
            V::Num(n) => self.type_error(&format!("Cannot convert {} to a BigInt", num_to_string(*n))),
            V::Undef => self.type_error("Cannot convert undefined to a BigInt"),
            V::Null => self.type_error("Cannot convert null to a BigInt"),
            V::Obj(_) => self.type_error("Cannot convert value to a BigInt"),
        }
    }

    /// ToIndex, for the `bits` argument of `asIntN` / `asUintN`.
    fn to_index(&mut self, v: &V) -> R<u64> {
        let n = self.to_num(v)?;
        let i = if n.is_nan() { 0.0 } else { n.trunc() };
        if !(0.0..=9_007_199_254_740_991.0).contains(&i) {
            return throw(self, "RangeError", "Invalid value: not (convertible to) a safe integer");
        }
        Ok(i as u64)
    }

    /// `BigInt.asIntN` / `BigInt.asUintN`. `None` for any other name.
    pub(super) fn bigint_static(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        if !matches!(name, "asIntN" | "asUintN") {
            return Ok(None);
        }
        let bits = self.to_index(&arg(args, 0))?;
        let x = self.to_bigint(&arg(args, 1))?;
        let r = if name == "asIntN" { BigInt::as_int_n(bits, &x) } else { BigInt::as_uint_n(bits, &x) };
        match r {
            Ok(v) => Ok(Some(V::BigInt(Rc::new(v)))),
            Err(e) => throw(self, "RangeError", &e.to_string()),
        }
    }

    /// `BigInt.prototype` methods, on a BigInt primitive or a `Object(bigint)` wrapper.
    pub(super) fn bigint_method(&mut self, b: &Rc<BigInt>, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "toString" => {
                let radix = match args.first() {
                    None | Some(V::Undef) => 10.0,
                    Some(r) => self.to_num(r)?,
                };
                let radix = if radix.is_nan() { 0.0 } else { radix.trunc() };
                // a radix outside 2..=36 is reported by `to_string_radix` as InvalidRadix (0 is never valid)
                let radix = if (2.0..=36.0).contains(&radix) { radix as u32 } else { 0 };
                match b.to_string_radix(radix) {
                    Ok(s) => V::str(&s),
                    Err(e) => return throw(self, "RangeError", &e.to_string()),
                }
            }
            "toLocaleString" => {
                // en-US only: grouping with commas (`1234n` gives "1,234"). `useGrouping: false` is honoured;
                // other locales and the currency/percent styles are not implemented for BigInt.
                let opts = args.get(1).cloned().unwrap_or(V::Undef);
                let grouping = if matches!(opts, V::Obj(_)) {
                    match self.get_chain(&opts, "useGrouping", &opts)? {
                        Some(v) if !matches!(v, V::Undef) => v.truthy(),
                        _ => true,
                    }
                } else {
                    true
                };
                V::str(&group_thousands(&b.to_string(), grouping))
            }
            "valueOf" => V::BigInt(b.clone()),
            _ => return Ok(None),
        }))
    }

    /// `Object(value)` called as a function: an object is itself, a BigInt is a wrapper, nothing is an empty object.
    pub(super) fn object_call(&self, args: &[V]) -> R {
        match args.first() {
            None | Some(V::Undef | V::Null) => Ok(V::object(vec![])),
            Some(V::Obj(_)) => Ok(args[0].clone()),
            Some(V::BigInt(b)) => Ok(bigint_wrapper(b)),
            Some(_) => Err(Ctl::Unsupported("call to Object(...)".into())),
        }
    }

    /// The Number of a value for `Number(x)`: a BigInt converts exactly to the nearest Number, anything
    /// else through ToNumber.
    pub(super) fn number_value(&mut self, v: &V) -> R<f64> {
        match self.to_primitive(v, "number")? {
            V::BigInt(b) => Ok(b.to_f64()),
            prim => self.to_num(&prim),
        }
    }
}

/// `Object(bigint)`: an object whose hidden `%bigint` slot holds the primitive.
pub(super) fn bigint_wrapper(b: &Rc<BigInt>) -> V {
    V::object(vec![("%bigint", V::BigInt(b.clone()))])
}

/// A BigInt reduced to 64 bits, signed or unsigned, as a typed array element holds it.
fn wrap64(signed: bool, b: &BigInt) -> BigInt {
    if signed { BigInt::as_int_n(64, b) } else { BigInt::as_uint_n(64, b) }.unwrap_or_default()
}

/// A 64-bit element value (`bits` read as signed or unsigned) as a BigInt primitive.
pub(super) fn bigint_from_bits(signed: bool, bits: u64) -> V {
    let b = if signed { BigInt::from_i64(bits as i64) } else { BigInt::from_u64(bits) };
    V::BigInt(Rc::new(b))
}

/// `BigInt64Array` (`Some(true)`) and `BigUint64Array` (`Some(false)`): their element signedness.
pub(super) fn bigint_typed_signed(kind: &str) -> Option<bool> {
    match kind {
        "BigInt64Array" => Some(true),
        "BigUint64Array" => Some(false),
        _ => None,
    }
}

impl Interp<'_> {
    /// `new BigInt64Array(length | iterable)` and `BigUint64Array`: each element is a BigInt wrapped to 64 bits.
    /// Built from an `ArrayBuffer` is not supported (its bytes are numbers here).
    pub(super) fn construct_bigint_typed(&mut self, kind: &str, a0: &V) -> R {
        let signed = bigint_typed_signed(kind).unwrap_or(true);
        let mut out: Vec<V> = Vec::new();
        match a0 {
            V::Undef => {}
            V::Num(n) => {
                let len = self.array_len(*n)?;
                out = vec![V::BigInt(Rc::new(BigInt::zero())); len];
            }
            V::Obj(_) if a0.own("%abuf").is_some() => {
                // the buffer's bytes, read as little-endian 64-bit elements
                let Some(bytes) = a0.own("%abytes").and_then(|b| b.array_items()) else {
                    return Err(super::eval::Ctl::Unsupported(format!("new {kind}(ArrayBuffer) without bytes")));
                };
                let raw: Vec<u8> = bytes.iter().map(|b| if let V::Num(n) = b { *n as u8 } else { 0 }).collect();
                for chunk in raw.chunks_exact(8) {
                    let bits = u64::from_le_bytes(chunk.try_into().unwrap_or([0; 8]));
                    out.push(bigint_from_bits(signed, bits));
                }
            }
            _ => {
                for v in self.iterate(a0)? {
                    let b = self.to_bigint(&v)?;
                    out.push(V::BigInt(Rc::new(wrap64(signed, &b))));
                }
            }
        }
        let a = V::array(out);
        a.set_own("%typed", V::str(kind));
        Ok(a)
    }

    /// `TypedArray.prototype.set(source, offset)` on a BigInt array: every element is a BigInt wrapped to 64 bits.
    pub(super) fn bigint_typed_set(&mut self, this: &V, signed: bool, args: &[V]) -> R {
        let off = match args.get(1) {
            Some(v) => self.to_num(v)? as usize,
            None => 0,
        };
        let mut vals = Vec::new();
        for v in self.iterate(&arg(args, 0))? {
            let b = self.to_bigint(&v)?;
            vals.push(V::BigInt(Rc::new(wrap64(signed, &b))));
        }
        if let V::Obj(o) = this {
            if let Kind::Array(items) = &mut *o.kind.borrow_mut() {
                if off + vals.len() > items.len() {
                    return Err(super::eval::Ctl::Unsupported("set: offset is out of bounds".into()));
                }
                for (i, v) in vals.into_iter().enumerate() {
                    items[off + i] = v;
                }
            }
        }
        Ok(V::Undef)
    }

    /// `BigInt64Array.from` / `.of` (and the unsigned kind): the values, converted as the constructor converts them.
    pub(super) fn bigint_typed_static(&mut self, kind: &str, name: &str, args: &[V]) -> R<Option<V>> {
        match name {
            "of" => Ok(Some(self.construct_bigint_typed(kind, &V::array(args.to_vec()))?)),
            "from" => {
                let f = arg(args, 1);
                let mut out = Vec::new();
                for (i, v) in self.iterate(&arg(args, 0))?.into_iter().enumerate() {
                    out.push(if f.is_function() { self.call(&f, V::Undef, vec![v, V::Num(i as f64)])? } else { v });
                }
                Ok(Some(self.construct_bigint_typed(kind, &V::array(out))?))
            }
            _ => Ok(None),
        }
    }

    /// `a[i] = v` on a BigInt64Array or BigUint64Array: `v` must be a BigInt (TypeError otherwise), wrapped to 64
    /// bits; an index past the end is ignored. `Ok(false)` for any other store.
    pub(super) fn bigint_typed_store(&mut self, obj: &V, key: &str, v: &V) -> R<bool> {
        let Some(V::Str(kind)) = obj.own("%typed") else { return Ok(false) };
        let Some(signed) = bigint_typed_signed(&kind) else { return Ok(false) };
        let Ok(i) = key.parse::<usize>() else { return Ok(false) };
        let b = self.to_bigint(v)?;
        let w = wrap64(signed, &b);
        if let V::Obj(o) = obj {
            if let Kind::Array(items) = &mut *o.kind.borrow_mut() {
                if let Some(slot) = items.get_mut(i) {
                    *slot = V::BigInt(Rc::new(w));
                }
            }
        }
        Ok(true)
    }

    /// `DataView` `getBigInt64`, `getBigUint64`, `setBigInt64`, `setBigUint64`. `None` for other names.
    pub(super) fn dataview_bigint(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let (is_set, signed) = match name {
            "getBigInt64" => (false, true),
            "getBigUint64" => (false, false),
            "setBigInt64" => (true, true),
            "setBigUint64" => (true, false),
            _ => return Ok(None),
        };
        let off = self.to_num(&arg(args, 0))?;
        let little = arg(args, if is_set { 2 } else { 1 }).truthy();
        let len = match this.own("byteLength") {
            Some(V::Num(n)) => n as usize,
            _ => 0,
        };
        if !off.is_finite() || off < 0.0 || off as usize + 8 > len {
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
            let v = self.to_bigint(&arg(args, 1))?;
            let bits = if signed { v.to_i64_wrapping() as u64 } else { v.to_u64_wrapping() };
            let mut bytes = bits.to_be_bytes().to_vec();
            if little {
                bytes.reverse();
            }
            if let Kind::Array(items) = &mut *store.kind.borrow_mut() {
                for (i, b) in bytes.into_iter().enumerate() {
                    if let Some(slot) = items.get_mut(base + off + i) {
                        *slot = V::Num(f64::from(b));
                    }
                }
            }
            return Ok(Some(V::Undef));
        }
        let mut raw: Vec<u8> = match &*store.kind.borrow() {
            Kind::Array(items) => items[base + off..base + off + 8]
                .iter()
                .map(|v| if let V::Num(n) = v { *n as u8 } else { 0 })
                .collect(),
            _ => vec![0; 8],
        };
        if little {
            raw.reverse();
        }
        let bits = u64::from_be_bytes(raw.try_into().unwrap_or([0; 8]));
        Ok(Some(bigint_from_bits(signed, bits)))
    }
}

/// Insert a comma every three digits of a decimal integer string (a leading `-` is kept).
fn group_thousands(decimal: &str, grouping: bool) -> String {
    if !grouping {
        return decimal.to_string();
    }
    let (sign, digits) = match decimal.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", decimal),
    };
    let mut out = String::with_capacity(decimal.len() + decimal.len() / 3);
    out.push_str(sign);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod locale_tests {
    use super::group_thousands;

    #[test]
    fn groups_decimal_digits_in_threes() {
        assert_eq!(group_thousands("0", true), "0");
        assert_eq!(group_thousands("999", true), "999");
        assert_eq!(group_thousands("1000", true), "1,000");
        assert_eq!(group_thousands("1234567", true), "1,234,567");
        assert_eq!(group_thousands("-1234567", true), "-1,234,567");
        assert_eq!(group_thousands("-123", true), "-123");
        assert_eq!(group_thousands("1234567", false), "1234567");
    }
}
