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
                Err(_) => throw(
                    self,
                    "SyntaxError",
                    &format!("Cannot convert {s} to a BigInt"),
                ),
            },
            V::Num(n) => {
                self.type_error(&format!("Cannot convert {} to a BigInt", num_to_string(*n)))
            }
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
            return throw(
                self,
                "RangeError",
                "Invalid value: not (convertible to) a safe integer",
            );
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
        let r = if name == "asIntN" {
            BigInt::as_int_n(bits, &x)
        } else {
            BigInt::as_uint_n(bits, &x)
        };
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
                let radix = if (2.0..=36.0).contains(&radix) {
                    radix as u32
                } else {
                    0
                };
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
    pub(super) fn object_call(&mut self, args: &[V]) -> R {
        match args.first() {
            None | Some(V::Undef | V::Null) => Ok(V::object(vec![])),
            Some(V::Obj(o)) if matches!(&*o.kind.borrow(), Kind::Symbol(..)) => {
                Ok(super::intrinsics::symbol_wrapper(&args[0]))
            }
            Some(V::Obj(_)) => Ok(args[0].clone()),
            Some(V::BigInt(b)) => Ok(bigint_wrapper(b)),
            Some(V::Num(_)) => self.construct_wrapper("Number", args),
            Some(V::Str(_)) => self.construct_wrapper("String", args),
            Some(V::Bool(_)) => self.construct_wrapper("Boolean", args),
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
