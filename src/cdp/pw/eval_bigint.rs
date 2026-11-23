//! `bigint` operators: ToNumeric, the rule that BigInts never mix with Numbers in arithmetic, and the
//! BigInt cases of comparison and equality. The Number paths stay in `eval.rs`.

use super::bigint::BigInt;
use super::eval::{throw, Interp, R};
use super::value::V;
use std::cmp::Ordering;
use std::rc::Rc;

const MIXED: &str = "Cannot mix BigInt and other types, use explicit conversions";

impl Interp<'_> {
    /// ToNumeric: the operand of an operator that accepts a Number or a BigInt. Objects are converted to
    /// a primitive first.
    pub(super) fn to_numeric(&mut self, v: &V) -> R {
        let p = match v {
            V::Obj(_) => self.to_primitive(v, "number")?,
            _ => v.clone(),
        };
        match p {
            V::BigInt(_) => Ok(p),
            other => Ok(V::Num(self.to_num(&other)?)),
        }
    }

    /// `- ~ `on a numeric operand. Unary `+` stays with `to_num`, which throws for a BigInt.
    pub(super) fn unary_numeric(&mut self, op: &str, v: &V) -> R {
        match self.to_numeric(v)? {
            V::BigInt(b) => {
                let r = if op == "-" { b.neg() } else { b.bitnot() };
                match r {
                    Ok(x) => Ok(V::BigInt(Rc::new(x))),
                    Err(e) => throw(self, "RangeError", &e.to_string()),
                }
            }
            other => {
                let n = self.to_num(&other)?;
                Ok(V::Num(if op == "-" {
                    -n
                } else {
                    f64::from(!(n as i64 as i32))
                }))
            }
        }
    }

    /// `++` / `--` on an operand: `(old numeric value, new value)`.
    pub(super) fn increment(&mut self, old: &V, inc: bool) -> R<(V, V)> {
        match self.to_numeric(old)? {
            V::BigInt(b) => {
                let one = BigInt::from_i64(1);
                let r = if inc { b.add(&one) } else { b.sub(&one) };
                match r {
                    Ok(x) => Ok((V::BigInt(b), V::BigInt(Rc::new(x)))),
                    Err(e) => throw(self, "RangeError", &e.to_string()),
                }
            }
            other => {
                let n = self.to_num(&other)?;
                Ok((V::Num(n), V::Num(if inc { n + 1.0 } else { n - 1.0 })))
            }
        }
    }

    /// The binary arithmetic and bitwise operators (`+` after string concatenation was ruled out).
    /// Both operands are converted with ToNumeric first, so their side effects happen once.
    pub(super) fn numeric_binary(&mut self, op: &str, a: &V, b: &V) -> R {
        let x = self.to_numeric(a)?;
        let y = self.to_numeric(b)?;
        match (&x, &y) {
            (V::Num(p), V::Num(q)) => Ok(V::Num(num_op(op, *p, *q))),
            (V::BigInt(p), V::BigInt(q)) => self.bigint_op(op, p, q),
            _ => self.type_error(MIXED),
        }
    }

    fn bigint_op(&mut self, op: &str, p: &BigInt, q: &BigInt) -> R {
        let r = match op {
            "+" => p.add(q),
            "-" => p.sub(q),
            "*" => p.mul(q),
            "/" => p.div(q),
            "%" => p.rem(q),
            "**" => p.pow(q),
            "&" => p.bitand(q),
            "|" => p.bitor(q),
            "^" => p.bitxor(q),
            "<<" => p.shl(q),
            ">>" => p.shr(q),
            _ => return self.type_error("BigInts have no unsigned right shift, use >> instead"),
        };
        match r {
            Ok(v) => Ok(V::BigInt(Rc::new(v))),
            Err(e) => throw(self, "RangeError", &e.to_string()),
        }
    }

    /// Relational comparison of two primitives (not both strings): `None` is `undefined`, which makes
    /// every relational operator false (NaN, or a string that is not a BigInt literal).
    pub(super) fn compare_numeric(&mut self, a: &V, b: &V) -> R<Option<Ordering>> {
        Ok(match (a, b) {
            (V::BigInt(x), V::Str(s)) => BigInt::parse_js_literal(s).ok().map(|y| x.cmp(&y)),
            (V::Str(s), V::BigInt(y)) => BigInt::parse_js_literal(s).ok().map(|x| x.cmp(y)),
            _ => {
                let x = self.to_numeric(a)?;
                let y = self.to_numeric(b)?;
                match (&x, &y) {
                    (V::Num(p), V::Num(q)) => p.partial_cmp(q),
                    (V::BigInt(p), V::BigInt(q)) => Some(p.cmp(q)),
                    (V::BigInt(p), V::Num(q)) => p.cmp_f64(*q),
                    (V::Num(p), V::BigInt(q)) => q.cmp_f64(*p).map(Ordering::reverse),
                    _ => None,
                }
            }
        })
    }

    /// Loose equality where one side is a BigInt and the other is not an object or nullish (those are
    /// handled by the caller). A string that is not a BigInt literal is simply unequal.
    pub(super) fn bigint_loose_eq(&mut self, a: &V, b: &V) -> bool {
        match (a, b) {
            (V::BigInt(x), V::BigInt(y)) => x == y,
            (V::BigInt(x), V::Num(n)) | (V::Num(n), V::BigInt(x)) => x.eq_f64(*n),
            (V::BigInt(x), V::Bool(t)) | (V::Bool(t), V::BigInt(x)) => {
                x.eq_f64(f64::from(u8::from(*t)))
            }
            (V::BigInt(x), V::Str(s)) | (V::Str(s), V::BigInt(x)) => {
                BigInt::parse_js_literal(s).is_ok_and(|y| **x == y)
            }
            _ => false,
        }
    }
}

/// The Number operators (ToInt32 for the bitwise ones, as `eval.rs` always did).
fn num_op(op: &str, p: f64, q: f64) -> f64 {
    match op {
        "+" => p + q,
        "-" => p - q,
        "*" => p * q,
        "/" => p / q,
        "%" => p % q,
        "**" => p.powf(q),
        "&" => f64::from((p as i64 as i32) & (q as i64 as i32)),
        "|" => f64::from((p as i64 as i32) | (q as i64 as i32)),
        "^" => f64::from((p as i64 as i32) ^ (q as i64 as i32)),
        "<<" => f64::from((p as i64 as i32).wrapping_shl(q as u32 & 31)),
        ">>" => f64::from((p as i64 as i32) >> (q as u32 & 31)),
        _ => f64::from((p as i64 as u32) >> (q as u32 & 31)),
    }
}
