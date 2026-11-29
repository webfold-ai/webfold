//! Global functions and namespaces: `Math`, the URI and base64 functions, `structuredClone`, `Reflect`, and the number and
//! string helpers `toLocaleString` / `normalize` / `fromCodePoint` need.

use super::eval::*;
use super::host::arg;
use super::objects::Found;
use super::value::*;
use std::rc::Rc;

const URI_RESERVED: &str = ";/?:@&=+$,#";
const URI_UNESCAPED_MARKS: &str = "-_.!~*'()";

fn percent_encode(s: &str, keep: impl Fn(char) -> bool) -> Result<String, ()> {
    let mut out = String::new();
    for c in s.chars() {
        if keep(c) {
            out.push(c);
        } else {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    Ok(out)
}

fn percent_decode(s: &str, preserve: &str) -> Result<String, ()> {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = s.get(i + 1..i + 3).ok_or(())?;
            let v = u8::from_str_radix(h, 16).map_err(|_| ())?;
            if v < 0x80 && preserve.contains(v as char) {
                out.extend_from_slice(&b[i..i + 3]);
            } else {
                out.push(v);
            }
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ())
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(super) fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

pub(super) fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let clean: Vec<u8> = clean.into_iter().take_while(|b| *b != b'=').collect();
    if clean.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::new();
    for chunk in clean.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            let v = B64.iter().position(|x| *x == c)? as u32;
            n |= v << (18 - 6 * i as u32);
        }
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Some(out)
}

/// Group the integer digits of `n` by three.
fn group_digits(int: &str) -> String {
    let b: Vec<char> = int.chars().collect();
    let mut out = String::new();
    for (i, c) in b.iter().enumerate() {
        if i > 0 && (b.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(*c);
    }
    out
}

/// `n.toLocaleString('en-US', options)` / `Intl.NumberFormat('en-US', options).format(n)`.
pub(super) fn format_number_en(
    n: f64,
    min_frac: usize,
    max_frac: usize,
    grouping: bool,
    style: &str,
    currency: &str,
    percent_scale: bool,
) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "∞".into() } else { "-∞".into() };
    }
    let v = if percent_scale { n * 100.0 } else { n };
    let neg = v < 0.0 || (v == 0.0 && v.is_sign_negative() && false);
    let a = v.abs();
    let mut s = format!("{a:.max_frac$}");
    if let Some(dot) = s.find('.') {
        let mut end = s.len();
        while end > dot + 1 + min_frac && s.ends_with('0') && s[..end].ends_with('0') {
            end -= 1;
            s.truncate(end);
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i.to_string(), f.to_string()),
        None => (s.clone(), String::new()),
    };
    let int = if grouping { group_digits(&int) } else { int };
    let mut body = if frac.is_empty() {
        int
    } else {
        format!("{int}.{frac}")
    };
    match style {
        "percent" => body.push('%'),
        "currency" => {
            let sym = match currency {
                "USD" => "$",
                "EUR" => "€",
                "GBP" => "£",
                "JPY" => "¥",
                "INR" => "₹",
                "CNY" => "CN¥",
                "KRW" => "₩",
                other => other,
            };
            body = if sym.len() > 1 && sym.chars().all(|c| c.is_ascii_alphabetic()) {
                format!("{sym}\u{a0}{body}")
            } else {
                format!("{sym}{body}")
            };
        }
        _ => {}
    }
    if neg && a != 0.0 {
        format!("-{body}")
    } else {
        body
    }
}

impl Interp<'_> {
    // ───────────────────────────── Math ─────────────────────────────

    fn random01(&mut self) -> f64 {
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(self.w().id());
        (h.finish() >> 11) as f64 / (1u64 << 53) as f64
    }

    pub(super) fn math_static(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        let mut nums = Vec::with_capacity(args.len());
        for a in args {
            nums.push(self.to_num(a)?);
        }
        let x = nums.first().copied().unwrap_or(f64::NAN);
        let y = nums.get(1).copied().unwrap_or(f64::NAN);
        let r = match name {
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
            "round" => {
                if x.is_nan() || x.is_infinite() {
                    x
                } else {
                    let r = (x + 0.5).floor();
                    if r == 0.0 && x < 0.0 {
                        -0.0
                    } else {
                        r
                    }
                }
            }
            "trunc" => x.trunc(),
            "abs" => x.abs(),
            "sqrt" => x.sqrt(),
            "cbrt" => x.cbrt(),
            "pow" => {
                if y == 0.0 {
                    1.0
                } else if x.abs() == 1.0 && y.is_infinite() {
                    f64::NAN
                } else {
                    x.powf(y)
                }
            }
            "sign" => {
                if x > 0.0 {
                    1.0
                } else if x < 0.0 {
                    -1.0
                } else {
                    x
                }
            }
            "random" => self.random01(),
            "sin" => x.sin(),
            "cos" => x.cos(),
            "tan" => x.tan(),
            "asin" => x.asin(),
            "acos" => x.acos(),
            "atan" => x.atan(),
            "atan2" => x.atan2(y),
            "sinh" => x.sinh(),
            "cosh" => x.cosh(),
            "tanh" => x.tanh(),
            "asinh" => x.asinh(),
            "acosh" => x.acosh(),
            "atanh" => x.atanh(),
            "exp" => x.exp(),
            "expm1" => x.exp_m1(),
            "log" => x.ln(),
            "log2" => x.log2(),
            "log10" => x.log10(),
            "log1p" => x.ln_1p(),
            "hypot" => nums.iter().map(|n| n * n).sum::<f64>().sqrt(),
            "fround" => f64::from(x as f32),
            "f16round" => super::f16::f16round(x),
            "clz32" => f64::from((x as i64 as u32).leading_zeros()),
            "imul" => f64::from((x as i64 as i32).wrapping_mul(y as i64 as i32)),
            _ => return Ok(None),
        };
        Ok(Some(V::Num(r)))
    }

    pub(super) fn math_constant(key: &str) -> Option<f64> {
        use std::f64::consts as c;
        Some(match key {
            "PI" => c::PI,
            "E" => c::E,
            "LN2" => c::LN_2,
            "LN10" => c::LN_10,
            "LOG2E" => c::LOG2_E,
            "LOG10E" => c::LOG10_E,
            "SQRT2" => c::SQRT_2,
            "SQRT1_2" => c::FRAC_1_SQRT_2,
            _ => return None,
        })
    }

    // ───────────────────────────── global functions ─────────────────────────────

    /// Calls of the global functions (`encodeURIComponent(x)`, `btoa(x)`, ...). `None` when `name` is not one.
    pub(super) fn call_global_fn(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        Ok(Some(match name {
            "encodeURIComponent" => {
                let s = self.to_str(&a0)?;
                V::str(
                    &percent_encode(&s, |c| {
                        c.is_ascii_alphanumeric() || URI_UNESCAPED_MARKS.contains(c)
                    })
                    .unwrap_or_default(),
                )
            }
            "encodeURI" => {
                let s = self.to_str(&a0)?;
                V::str(
                    &percent_encode(&s, |c| {
                        c.is_ascii_alphanumeric()
                            || URI_UNESCAPED_MARKS.contains(c)
                            || URI_RESERVED.contains(c)
                    })
                    .unwrap_or_default(),
                )
            }
            "decodeURIComponent" | "decodeURI" => {
                let s = self.to_str(&a0)?;
                let preserve = if name == "decodeURI" {
                    URI_RESERVED
                } else {
                    ""
                };
                match percent_decode(&s, preserve) {
                    Ok(d) => V::str(&d),
                    Err(()) => return throw(self, "URIError", "URI malformed").map(Some),
                }
            }
            "escape" => {
                let s = self.to_str(&a0)?;
                let mut out = String::new();
                for c in s.chars() {
                    if c.is_ascii_alphanumeric() || "@*_+-./".contains(c) {
                        out.push(c);
                    } else if (c as u32) < 256 {
                        out.push_str(&format!("%{:02X}", c as u32));
                    } else {
                        out.push_str(&format!("%u{:04X}", c as u32));
                    }
                }
                V::str(&out)
            }
            "unescape" => {
                let s = self.to_str(&a0)?;
                let cs: Vec<char> = s.chars().collect();
                let mut out = String::new();
                let mut i = 0;
                while i < cs.len() {
                    if cs[i] == '%' {
                        if cs.get(i + 1) == Some(&'u') && i + 6 <= cs.len() {
                            let h: String = cs[i + 2..i + 6].iter().collect();
                            if let Some(c) =
                                u32::from_str_radix(&h, 16).ok().and_then(char::from_u32)
                            {
                                out.push(c);
                                i += 6;
                                continue;
                            }
                        } else if i + 3 <= cs.len() {
                            let h: String = cs[i + 1..i + 3].iter().collect();
                            if let Some(c) =
                                u32::from_str_radix(&h, 16).ok().and_then(char::from_u32)
                            {
                                out.push(c);
                                i += 3;
                                continue;
                            }
                        }
                    }
                    out.push(cs[i]);
                    i += 1;
                }
                V::str(&out)
            }
            "btoa" => {
                let s = self.to_str(&a0)?;
                let mut bytes = Vec::new();
                for c in s.chars() {
                    if (c as u32) > 255 {
                        return throw(self, "InvalidCharacterError", "Failed to execute 'btoa' on 'Window': The string to be encoded contains characters outside of the Latin1 range.").map(Some);
                    }
                    bytes.push(c as u32 as u8);
                }
                V::str(&base64_encode(&bytes))
            }
            "atob" => {
                let s = self.to_str(&a0)?;
                match base64_decode(&s) {
                    Some(b) => V::str(&b.iter().map(|x| char::from(*x)).collect::<String>()),
                    None => return throw(self, "InvalidCharacterError", "Failed to execute 'atob' on 'Window': The string to be decoded is not correctly encoded.").map(Some),
                }
            }
            "structuredClone" => {
                let mut seen: Vec<(*const Obj, V)> = Vec::new();
                self.transfer_buffers(&arg(&args, 1), &mut seen)?;
                self.structured_clone(&a0, &mut seen, 0)?
            }
            "isNaN" => V::Bool(self.to_num(&a0)?.is_nan()),
            "isFinite" => V::Bool(self.to_num(&a0)?.is_finite()),
            _ => return Ok(None),
        }))
    }

    pub(super) fn structured_clone_value(&mut self, v: &V, seen: &mut Vec<(*const Obj, V)>) -> R {
        self.structured_clone(v, seen, 0)
    }

    fn structured_clone(&mut self, v: &V, seen: &mut Vec<(*const Obj, V)>, depth: usize) -> R {
        let V::Obj(o) = v else { return Ok(v.clone()) };
        if depth > 500 || super::stack::low() {
            return throw(self, "RangeError", "Maximum call stack size exceeded");
        }
        if let Some((_, c)) = seen.iter().find(|(p, _)| *p == Rc::as_ptr(o)) {
            return Ok(c.clone());
        }
        if v.is_function() || v.host_kind().is_some() {
            return throw(self, "DataCloneError", "The object could not be cloned.");
        }
        enum K {
            Arr(Vec<V>),
            Set(Vec<V>),
            Map(Vec<(V, V)>),
            Err,
            Regex(Rc<super::jsre::JsRegex>, Rc<str>),
            Plain,
            Buffer(Vec<u8>),
            View(super::bytes::View, bool),
        }
        let k = match &*o.kind.borrow() {
            Kind::Array(a) => K::Arr(a.clone()),
            Kind::ArrayBuffer(st) => K::Buffer(st.data.borrow().clone()),
            Kind::Typed(v) => K::View(v.clone(), false),
            Kind::DataView(v) => K::View(v.clone(), true),
            Kind::Set(a) => K::Set(a.clone()),
            Kind::Map(a) => K::Map(a.clone()),
            Kind::Error => K::Err,
            Kind::Regex(r, f) => K::Regex(r.clone(), f.clone()),
            Kind::Plain => K::Plain,
            _ => return throw(self, "DataCloneError", "The object could not be cloned."),
        };
        match k {
            K::Buffer(bytes) => {
                let out = self.buffer_from_bytes(bytes);
                seen.push((Rc::as_ptr(o), out.clone()));
                Ok(out)
            }
            // a view clones its buffer (once, through `seen`, so views of one buffer stay aliased) and keeps its window
            K::View(view, is_dv) => {
                let buf = self.structured_clone(&view.buf, seen, depth + 1)?;
                let out = if is_dv {
                    V::Obj(Obj::new(Kind::DataView(super::bytes::View { buf, ..view })))
                } else {
                    V::Obj(Obj::new(Kind::Typed(super::bytes::View { buf, ..view })))
                };
                seen.push((Rc::as_ptr(o), out.clone()));
                Ok(out)
            }
            K::Arr(a) => {
                let out = V::array(Vec::new());
                if let V::Obj(oo) = &out {
                    seen.push((Rc::as_ptr(o), out.clone()));
                    let mut items = Vec::new();
                    for x in a {
                        items.push(self.structured_clone(&x, seen, depth + 1)?);
                    }
                    *oo.kind.borrow_mut() = Kind::Array(items);
                }
                Ok(out)
            }
            K::Set(a) => {
                let out = V::Obj(Obj::new(Kind::Set(Vec::new())));
                seen.push((Rc::as_ptr(o), out.clone()));
                let mut items = Vec::new();
                for x in a {
                    items.push(self.structured_clone(&x, seen, depth + 1)?);
                }
                if let V::Obj(oo) = &out {
                    *oo.kind.borrow_mut() = Kind::Set(items);
                }
                Ok(out)
            }
            K::Map(a) => {
                let out = V::Obj(Obj::new(Kind::Map(Vec::new())));
                seen.push((Rc::as_ptr(o), out.clone()));
                let mut items = Vec::new();
                for (kk, x) in a {
                    items.push((
                        self.structured_clone(&kk, seen, depth + 1)?,
                        self.structured_clone(&x, seen, depth + 1)?,
                    ));
                }
                if let V::Obj(oo) = &out {
                    *oo.kind.borrow_mut() = Kind::Map(items);
                }
                Ok(out)
            }
            K::Err => {
                let e = self.make_error("Error", "");
                for key in ["name", "message", "stack"] {
                    if let Some(x) = v.own(key) {
                        e.set_own(key, x);
                    }
                }
                Ok(e)
            }
            K::Regex(r, f) => Ok(V::Obj(Obj::new(Kind::Regex(r, f)))),
            K::Plain => {
                let out = if v.own("%date").is_some() {
                    V::object(vec![("%date", v.own("%date").unwrap_or(V::Undef))])
                } else {
                    V::object(vec![])
                };
                seen.push((Rc::as_ptr(o), out.clone()));
                for (key, x) in self.enumerable_entries(v) {
                    let c = self.structured_clone(&x, seen, depth + 1)?;
                    out.set_own(&key, c);
                }
                if v.own("%date").is_some() {
                    out.set_own("%date", v.own("%date").unwrap_or(V::Undef));
                }
                Ok(out)
            }
        }
    }

    // ───────────────────────────── Reflect ─────────────────────────────

    pub(super) fn reflect_static(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        let a0 = arg(args, 0);
        Ok(Some(match name {
            "ownKeys" => {
                let mut keys: Vec<V> = self
                    .own_keys(&a0, true)
                    .into_iter()
                    .map(|k| V::str(&k))
                    .collect();
                keys.extend(self.own_symbols(&a0));
                V::array(keys)
            }
            "has" => {
                let k = self.to_prop_key(&arg(args, 1))?;
                V::Bool(
                    self.has_own(&a0, &k)
                        || self.find_prop(&a0, &k).is_some()
                        || !matches!(self.get_member(&a0, &k)?, V::Undef),
                )
            }
            "get" => {
                let k = self.to_prop_key(&arg(args, 1))?;
                match args.get(2) {
                    Some(recv)
                        if a0.host_kind().is_none()
                            && matches!(&a0, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Plain)) =>
                    {
                        // an own accessor runs with the receiver; anything else (an array's `length` and
                        // elements, a builtin method) is read as it is
                        match self.get_chain(&a0, &k, recv)? {
                            Some(v) => v,
                            None => self.get_member(&a0, &k)?,
                        }
                    }
                    _ => self.get_member(&a0, &k)?,
                }
            }
            "set" => {
                let k = self.to_prop_key(&arg(args, 1))?;
                self.set_member(&a0, &k, arg(args, 2))?;
                V::Bool(true)
            }
            "getPrototypeOf" => self
                .object_static("getPrototypeOf", &[a0])?
                .unwrap_or(V::Null),
            "setPrototypeOf" => {
                self.object_static("setPrototypeOf", &[a0, arg(args, 1)])?;
                V::Bool(true)
            }
            "defineProperty" => {
                let k = self.to_prop_key(&arg(args, 1))?;
                V::Bool(self.define_property(&a0, &k, &arg(args, 2)).is_ok())
            }
            "deleteProperty" => {
                let k = self.to_prop_key(&arg(args, 1))?;
                if let V::Obj(o) = &a0 {
                    if o.flags.get() & (FROZEN | SEALED) != 0 {
                        return Ok(Some(V::Bool(false)));
                    }
                    o.props.borrow_mut().retain(|(pk, _)| **pk != *k);
                    o.accessors.borrow_mut().retain(|a| *a.key != *k);
                }
                V::Bool(true)
            }
            "getOwnPropertyDescriptor" => {
                let k = self.to_prop_key(&arg(args, 1))?;
                self.property_descriptor(&a0, &k)?
            }
            "apply" => {
                let list = match args.get(2) {
                    Some(a) if !a.is_nullish() => self.iterate(a)?,
                    _ => Vec::new(),
                };
                self.call(&a0, arg(args, 1), list)?
            }
            "construct" => {
                let list = match args.get(1) {
                    Some(a) if !a.is_nullish() => self.iterate(a)?,
                    _ => Vec::new(),
                };
                self.construct(&a0, list)?
            }
            "isExtensible" => self
                .object_static("isExtensible", &[a0])?
                .unwrap_or(V::Bool(true)),
            "preventExtensions" => {
                self.object_static("preventExtensions", &[a0])?;
                V::Bool(true)
            }
            _ => return Ok(None),
        }))
    }

    // ───────────────────────────── number formatting ─────────────────────────────

    /// `Number.prototype.toLocaleString` / `Intl.NumberFormat.prototype.format` with options.
    pub(super) fn format_number_with(&mut self, n: f64, opts: &V) -> R<String> {
        let get = |me: &mut Self, k: &str| -> R<Option<V>> {
            if matches!(opts, V::Obj(_)) {
                Ok(me
                    .get_chain(opts, k, opts)?
                    .filter(|v| !matches!(v, V::Undef)))
            } else {
                Ok(None)
            }
        };
        let style = match get(self, "style")? {
            Some(v) => self.to_str(&v)?,
            None => "decimal".into(),
        };
        let currency = match get(self, "currency")? {
            Some(v) => self.to_str(&v)?.to_ascii_uppercase(),
            None => "USD".into(),
        };
        let default_max = if style == "currency" {
            2
        } else if style == "percent" {
            0
        } else {
            3
        };
        let default_min = if style == "currency" { 2 } else { 0 };
        let min_frac = match get(self, "minimumFractionDigits")? {
            Some(v) => self.to_num(&v)? as usize,
            None => default_min,
        };
        let max_frac = match get(self, "maximumFractionDigits")? {
            Some(v) => (self.to_num(&v)? as usize).max(min_frac),
            None => default_max.max(min_frac),
        };
        let grouping = get(self, "useGrouping")?.map_or(true, |v| v.truthy());
        let mut s = format_number_en(
            n,
            min_frac,
            max_frac,
            grouping,
            &style,
            &currency,
            style == "percent",
        );
        if let Some(d) = get(self, "minimumIntegerDigits")? {
            let want = self.to_num(&d)? as usize;
            let digits = s
                .chars()
                .take_while(|c| *c != '.')
                .filter(char::is_ascii_digit)
                .count();
            if want > digits {
                s = format!("{}{s}", "0".repeat(want - digits));
            }
        }
        Ok(s)
    }

    pub(super) fn number_extra_method(&mut self, n: f64, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "toLocaleString" => {
                let s = self.format_number_with(n, &arg(args, 1))?;
                V::str(&s)
            }
            "toPrecision" => {
                if matches!(args.first(), None | Some(V::Undef)) {
                    return Ok(Some(V::str(&num_to_string(n))));
                }
                let p = self.to_num(&arg(args, 0))? as usize;
                if p == 0 || p > 100 {
                    return throw(
                        self,
                        "RangeError",
                        "toPrecision() argument must be between 1 and 100",
                    )
                    .map(Some);
                }
                if n == 0.0 {
                    return Ok(Some(V::str(&format!("{:.*}", p - 1, 0.0))));
                }
                let e = n.abs().log10().floor() as i32;
                if e < -6 || e >= p as i32 {
                    let s = format!("{:.*e}", p - 1, n);
                    let (m, ex) = s.split_once('e').unwrap_or((&s, "0"));
                    let exn: i32 = ex.parse().unwrap_or(0);
                    V::str(&format!(
                        "{m}e{}{}",
                        if exn >= 0 { "+" } else { "-" },
                        exn.abs()
                    ))
                } else {
                    V::str(&format!("{:.*}", (p as i32 - 1 - e).max(0) as usize, n))
                }
            }
            "toExponential" => {
                let s = match args.first() {
                    Some(v) if !matches!(v, V::Undef) => {
                        let d = self.to_num(v)? as usize;
                        format!("{n:.d$e}")
                    }
                    _ => format!("{n:e}"),
                };
                let (m, ex) = s.split_once('e').unwrap_or((&s, "0"));
                let exn: i32 = ex.parse().unwrap_or(0);
                V::str(&format!(
                    "{m}e{}{}",
                    if exn >= 0 { "+" } else { "-" },
                    exn.abs()
                ))
            }
            "toString" if matches!(args.first(), Some(V::Num(r)) if (2.0..=36.0).contains(r) && n.fract() != 0.0) =>
            {
                // radix conversion of a fraction
                let radix = if let Some(V::Num(r)) = args.first() {
                    *r as u32
                } else {
                    10
                };
                let neg = n < 0.0;
                let mut int = n.abs().trunc();
                let mut frac = n.abs().fract();
                let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
                let mut ip = String::new();
                if int == 0.0 {
                    ip.push('0');
                }
                while int > 0.0 {
                    ip.insert(0, digits[(int % f64::from(radix)) as usize] as char);
                    int = (int / f64::from(radix)).floor();
                }
                let mut fp = String::new();
                for _ in 0..52 {
                    if frac == 0.0 {
                        break;
                    }
                    frac *= f64::from(radix);
                    let d = frac.trunc();
                    fp.push(digits[d as usize] as char);
                    frac -= d;
                }
                V::str(&format!(
                    "{}{ip}{}{fp}",
                    if neg { "-" } else { "" },
                    if fp.is_empty() { "" } else { "." }
                ))
            }
            _ => return Ok(None),
        }))
    }

    // ───────────────────────────── strings ─────────────────────────────

    pub(super) fn string_static(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "fromCodePoint" => {
                let mut s = String::new();
                for a in args {
                    let n = self.to_num(a)?;
                    match char::from_u32(n as u32).filter(|_| n.fract() == 0.0 && n >= 0.0) {
                        Some(c) => s.push(c),
                        None => {
                            return throw(
                                self,
                                "RangeError",
                                &format!("Invalid code point {}", num_to_string(n)),
                            )
                            .map(Some)
                        }
                    }
                }
                V::str(&s)
            }
            "raw" => {
                let strings = arg(args, 0);
                let raw = self.get_member(&strings, "raw")?;
                let parts = self.iterate(&raw)?;
                let mut out = String::new();
                for (i, p) in parts.iter().enumerate() {
                    out.push_str(&self.to_str(p)?);
                    if i + 1 < parts.len() {
                        if let Some(sub) = args.get(i + 1) {
                            out.push_str(&self.to_str(sub)?);
                        }
                    }
                }
                V::str(&out)
            }
            _ => return Ok(None),
        }))
    }

    /// `s.normalize(form)` for the Latin letters with combining marks pages carry in practice.
    pub(super) fn normalize_str(s: &str, form: &str) -> String {
        const PAIRS: &[(char, char, char)] = &[
            ('a', '\u{300}', 'à'),
            ('a', '\u{301}', 'á'),
            ('a', '\u{302}', 'â'),
            ('a', '\u{303}', 'ã'),
            ('a', '\u{308}', 'ä'),
            ('a', '\u{30a}', 'å'),
            ('e', '\u{300}', 'è'),
            ('e', '\u{301}', 'é'),
            ('e', '\u{302}', 'ê'),
            ('e', '\u{308}', 'ë'),
            ('i', '\u{300}', 'ì'),
            ('i', '\u{301}', 'í'),
            ('i', '\u{302}', 'î'),
            ('i', '\u{308}', 'ï'),
            ('o', '\u{300}', 'ò'),
            ('o', '\u{301}', 'ó'),
            ('o', '\u{302}', 'ô'),
            ('o', '\u{303}', 'õ'),
            ('o', '\u{308}', 'ö'),
            ('u', '\u{300}', 'ù'),
            ('u', '\u{301}', 'ú'),
            ('u', '\u{302}', 'û'),
            ('u', '\u{308}', 'ü'),
            ('n', '\u{303}', 'ñ'),
            ('c', '\u{327}', 'ç'),
            ('y', '\u{301}', 'ý'),
            ('y', '\u{308}', 'ÿ'),
            ('A', '\u{300}', 'À'),
            ('A', '\u{301}', 'Á'),
            ('A', '\u{302}', 'Â'),
            ('A', '\u{303}', 'Ã'),
            ('A', '\u{308}', 'Ä'),
            ('A', '\u{30a}', 'Å'),
            ('E', '\u{300}', 'È'),
            ('E', '\u{301}', 'É'),
            ('E', '\u{302}', 'Ê'),
            ('E', '\u{308}', 'Ë'),
            ('I', '\u{300}', 'Ì'),
            ('I', '\u{301}', 'Í'),
            ('I', '\u{302}', 'Î'),
            ('I', '\u{308}', 'Ï'),
            ('O', '\u{300}', 'Ò'),
            ('O', '\u{301}', 'Ó'),
            ('O', '\u{302}', 'Ô'),
            ('O', '\u{303}', 'Õ'),
            ('O', '\u{308}', 'Ö'),
            ('U', '\u{300}', 'Ù'),
            ('U', '\u{301}', 'Ú'),
            ('U', '\u{302}', 'Û'),
            ('U', '\u{308}', 'Ü'),
            ('N', '\u{303}', 'Ñ'),
            ('C', '\u{327}', 'Ç'),
        ];
        let decompose = matches!(form, "NFD" | "NFKD");
        let mut out: Vec<char> = Vec::new();
        for c in s.chars() {
            if decompose {
                if let Some((b, m, _)) = PAIRS.iter().find(|(_, _, comp)| *comp == c) {
                    out.push(*b);
                    out.push(*m);
                    continue;
                }
                out.push(c);
            } else {
                if let Some(prev) = out.last().copied() {
                    if let Some((_, _, comp)) = PAIRS.iter().find(|(b, m, _)| *b == prev && *m == c)
                    {
                        out.pop();
                        out.push(*comp);
                        continue;
                    }
                }
                out.push(c);
            }
        }
        out.into_iter().collect()
    }

    pub(super) fn find_data(&mut self, v: &V, key: &str) -> Option<V> {
        match self.find_prop(v, key) {
            Some(Found::Data(x)) => Some(x),
            _ => None,
        }
    }
}
