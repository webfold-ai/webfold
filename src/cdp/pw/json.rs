//! `JSON.parse` (insertion order kept, `reviver`) and `JSON.stringify` (`toJSON`, `replacer`, `space`).

use super::eval::*;
use super::host::arg;
use super::value::*;
use std::rc::Rc;

/// How deeply `JSON.parse` and `JSON.stringify` follow nested arrays and objects. Past it they throw a `RangeError`
/// (as Chrome's `JSON.stringify` does on very deep data), and so they do when the native stack is nearly used up.
pub(super) const MAX_JSON_DEPTH: usize = 5000;

struct P<'a> {
    c: &'a [char],
    i: usize,
    depth: usize,
    /// The input nests deeper than `MAX_JSON_DEPTH`: a `RangeError`, not a `SyntaxError`.
    too_deep: bool,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.c.len() && matches!(self.c[self.i], ' ' | '\t' | '\n' | '\r') {
            self.i += 1;
        }
    }

    fn err(&self) -> String {
        match self.c.get(self.i) {
            Some(ch) => format!("Unexpected token {ch} in JSON at position {}", self.i),
            None => "Unexpected end of JSON input".to_string(),
        }
    }

    fn value(&mut self) -> Result<V, String> {
        self.depth += 1;
        if self.depth > MAX_JSON_DEPTH || super::stack::low() {
            self.too_deep = true;
            return Err("Maximum call stack size exceeded".to_string());
        }
        let r = self.value_inner();
        self.depth -= 1;
        r
    }

    fn value_inner(&mut self) -> Result<V, String> {
        self.ws();
        let Some(&ch) = self.c.get(self.i) else {
            return Err(self.err());
        };
        match ch {
            '{' => {
                self.i += 1;
                let o = V::object(vec![]);
                self.ws();
                if self.c.get(self.i) == Some(&'}') {
                    self.i += 1;
                    return Ok(o);
                }
                loop {
                    self.ws();
                    if self.c.get(self.i) != Some(&'"') {
                        return Err(self.err());
                    }
                    let k = self.string()?;
                    self.ws();
                    if self.c.get(self.i) != Some(&':') {
                        return Err(self.err());
                    }
                    self.i += 1;
                    let v = self.value()?;
                    o.set_own(&k, v);
                    self.ws();
                    match self.c.get(self.i) {
                        Some(',') => self.i += 1,
                        Some('}') => {
                            self.i += 1;
                            return Ok(o);
                        }
                        _ => return Err(self.err()),
                    }
                }
            }
            '[' => {
                self.i += 1;
                let mut items = Vec::new();
                self.ws();
                if self.c.get(self.i) == Some(&']') {
                    self.i += 1;
                    return Ok(V::array(items));
                }
                loop {
                    items.push(self.value()?);
                    self.ws();
                    match self.c.get(self.i) {
                        Some(',') => self.i += 1,
                        Some(']') => {
                            self.i += 1;
                            return Ok(V::array(items));
                        }
                        _ => return Err(self.err()),
                    }
                }
            }
            '"' => Ok(V::str(&self.string()?)),
            't' if self.lit("true") => Ok(V::Bool(true)),
            'f' if self.lit("false") => Ok(V::Bool(false)),
            'n' if self.lit("null") => Ok(V::Null),
            '-' | '0'..='9' => {
                let s = self.i;
                if self.c[self.i] == '-' {
                    self.i += 1;
                }
                while self.i < self.c.len()
                    && (self.c[self.i].is_ascii_digit()
                        || matches!(self.c[self.i], '.' | 'e' | 'E' | '+' | '-'))
                {
                    self.i += 1;
                }
                let t: String = self.c[s..self.i].iter().collect();
                t.parse::<f64>().map(V::Num).map_err(|_| self.err())
            }
            _ => Err(self.err()),
        }
    }

    fn lit(&mut self, w: &str) -> bool {
        let n = w.chars().count();
        if self.c.len() >= self.i + n && self.c[self.i..self.i + n].iter().copied().eq(w.chars()) {
            self.i += n;
            true
        } else {
            false
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut out = String::new();
        while let Some(&ch) = self.c.get(self.i) {
            self.i += 1;
            match ch {
                '"' => return Ok(out),
                '\\' => {
                    let Some(&e) = self.c.get(self.i) else {
                        return Err(self.err());
                    };
                    self.i += 1;
                    match e {
                        'n' => out.push('\n'),
                        't' => out.push('\t'),
                        'r' => out.push('\r'),
                        'b' => out.push('\u{8}'),
                        'f' => out.push('\u{c}'),
                        '/' => out.push('/'),
                        '\\' => out.push('\\'),
                        '"' => out.push('"'),
                        'u' => {
                            let h: String = self
                                .c
                                .get(self.i..self.i + 4)
                                .ok_or_else(|| self.err())?
                                .iter()
                                .collect();
                            self.i += 4;
                            let mut cp = u32::from_str_radix(&h, 16).map_err(|_| self.err())?;
                            // a surrogate pair
                            if (0xD800..0xDC00).contains(&cp)
                                && self.c.get(self.i) == Some(&'\\')
                                && self.c.get(self.i + 1) == Some(&'u')
                            {
                                let h2: String = self
                                    .c
                                    .get(self.i + 2..self.i + 6)
                                    .map(|x| x.iter().collect())
                                    .unwrap_or_default();
                                if let Ok(lo) = u32::from_str_radix(&h2, 16) {
                                    if (0xDC00..0xE000).contains(&lo) {
                                        cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                                        self.i += 6;
                                    }
                                }
                            }
                            out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                        }
                        _ => {
                            self.i -= 1;
                            return Err(self.err());
                        }
                    }
                }
                c if (c as u32) < 0x20 => {
                    self.i -= 1;
                    return Err(self.err());
                }
                c => out.push(c),
            }
        }
        Err("Unexpected end of JSON input".into())
    }
}

fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

struct Ctx {
    replacer_fn: Option<V>,
    allow: Option<Vec<String>>,
    gap: String,
    stack: Vec<*const Obj>,
}

impl Interp<'_> {
    pub(super) fn json_parse(&mut self, text: &str, reviver: &V) -> R {
        let chars: Vec<char> = text.chars().collect();
        let mut p = P {
            c: &chars,
            i: 0,
            depth: 0,
            too_deep: false,
        };
        let v = match p.value() {
            Ok(v) => v,
            Err(e) if p.too_deep => return throw(self, "RangeError", &e),
            Err(e) => return throw(self, "SyntaxError", &e),
        };
        p.ws();
        if p.i < chars.len() {
            let e = p.err();
            return throw(self, "SyntaxError", &e);
        }
        if reviver.is_function() {
            let holder = V::object(vec![]);
            holder.set_own("", v);
            return self.revive_json(&holder, "", reviver);
        }
        Ok(v)
    }

    fn revive_json(&mut self, holder: &V, key: &str, reviver: &V) -> R {
        self.nest_enter()?;
        let r = self.revive_json_inner(holder, key, reviver);
        self.nest_leave();
        r
    }

    fn revive_json_inner(&mut self, holder: &V, key: &str, reviver: &V) -> R {
        let val = self.get_member(holder, key)?;
        if matches!(val, V::Obj(_)) {
            let keys: Vec<String> = if val.is_array() {
                (0..val.array_items().map_or(0, |a| a.len()))
                    .map(|i| i.to_string())
                    .collect()
            } else {
                self.own_keys(&val, false)
            };
            for k in keys {
                let nv = self.revive_json(&val, &k, reviver)?;
                if matches!(nv, V::Undef) {
                    if let V::Obj(o) = &val {
                        o.props.borrow_mut().retain(|(pk, _)| **pk != *k);
                    }
                } else {
                    self.set_member(&val, &k, nv)?;
                }
            }
        }
        self.call(reviver, holder.clone(), vec![V::str(key), val])
    }

    pub(super) fn json_stringify_full(
        &mut self,
        v: &V,
        replacer: &V,
        space: &V,
    ) -> R<Option<String>> {
        let mut ctx = Ctx {
            replacer_fn: None,
            allow: None,
            gap: String::new(),
            stack: Vec::new(),
        };
        if replacer.is_function() {
            ctx.replacer_fn = Some(replacer.clone());
        } else if let Some(items) = replacer.array_items() {
            let mut keys = Vec::new();
            for i in items {
                if matches!(i, V::Str(_) | V::Num(_)) {
                    keys.push(self.to_str(&i)?);
                }
            }
            ctx.allow = Some(keys);
        }
        ctx.gap = match space {
            V::Num(n) => " ".repeat((*n as i64).clamp(0, 10) as usize),
            V::Str(s) => s.chars().take(10).collect(),
            _ => String::new(),
        };
        let holder = V::object(vec![]);
        holder.set_own("", v.clone());
        self.json_ser(&holder, "", v.clone(), &mut ctx, "")
    }

    fn json_ser(
        &mut self,
        holder: &V,
        key: &str,
        mut value: V,
        ctx: &mut Ctx,
        indent: &str,
    ) -> R<Option<String>> {
        if matches!(value, V::Obj(_)) {
            if value.own("%date").is_some() && self.user_proto_lookup(&value, "toJSON")?.is_none() {
                // a Date serializes through its own toJSON (its ISO string), which is not a data property
                if let Some(s) = self.date_method(&value, "toJSON", &[])? {
                    value = s;
                }
            }
            let is_symbol =
                matches!(&value, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Symbol(..)));
            let date_builtin =
                value.own("%date").is_some() && self.user_proto_lookup(&value, "toJSON")?.is_none();
            let to_json = if value.is_array() || date_builtin || is_symbol {
                V::Undef
            } else {
                match self.find_data(&value, "toJSON") {
                    Some(f) => f,
                    None => self
                        .user_proto_lookup(&value, "toJSON")?
                        .unwrap_or(V::Undef),
                }
            };
            if to_json.is_function() {
                value = self.call(&to_json, value.clone(), vec![V::str(key)])?;
            }
        } else if matches!(value, V::BigInt(_)) {
            if let Some(f) = self.user_proto_lookup(&value, "toJSON")? {
                if f.is_function() {
                    value = self.call(&f, value.clone(), vec![V::str(key)])?;
                }
            }
        }
        if let Some(f) = ctx.replacer_fn.clone() {
            value = self.call(&f, holder.clone(), vec![V::str(key), value])?;
        }
        Ok(match &value {
            V::Undef => None,
            V::Null => Some("null".into()),
            V::Bool(b) => Some(b.to_string()),
            V::Num(n) => Some(if n.is_finite() {
                num_to_string(*n)
            } else {
                "null".into()
            }),
            V::Str(s) => Some(quote(s)),
            V::BigInt(_) => {
                return throw(self, "TypeError", "Do not know how to serialize a BigInt")
                    .map(|_: V| None)
            }
            V::Obj(o) => {
                if value.is_function() || matches!(&*o.kind.borrow(), Kind::Symbol(..)) {
                    return Ok(None);
                }
                let ptr = Rc::as_ptr(o);
                if ctx.stack.contains(&ptr) {
                    return throw(self, "TypeError", "Converting circular structure to JSON")
                        .map(|_: V| None);
                }
                if ctx.stack.len() > MAX_JSON_DEPTH || super::stack::low() {
                    return throw(self, "RangeError", "Maximum call stack size exceeded")
                        .map(|_: V| None);
                }
                ctx.stack.push(ptr);
                let inner = format!("{indent}{}", ctx.gap);
                // a typed array serializes as an object of its indexes, not as an array
                let out = if let Some(items) = value
                    .array_items()
                    .filter(|_| super::typed_array::typed_view(&value).is_none())
                {
                    let mut parts = Vec::new();
                    for (i, x) in items.into_iter().enumerate() {
                        let s = self.json_ser(&value, &i.to_string(), x, ctx, &inner)?;
                        parts.push(s.unwrap_or_else(|| "null".into()));
                    }
                    if parts.is_empty() {
                        "[]".to_string()
                    } else if ctx.gap.is_empty() {
                        format!("[{}]", parts.join(","))
                    } else {
                        format!(
                            "[\n{inner}{}\n{indent}]",
                            parts.join(&format!(",\n{inner}"))
                        )
                    }
                } else if value.host_kind().is_some()
                    || matches!(
                        &*o.kind.borrow(),
                        Kind::Set(_) | Kind::Map(_) | Kind::Regex(..) | Kind::Promise(_)
                    )
                {
                    "{}".to_string()
                } else if matches!(&*o.kind.borrow(), Kind::Error) {
                    "{}".to_string()
                } else {
                    let entries = match &ctx.allow {
                        Some(keys) => {
                            let mut out = Vec::new();
                            for k in keys {
                                let x = self.get_member(&value, k)?;
                                out.push((k.clone(), x));
                            }
                            out
                        }
                        None => self.enumerable_entries(&value),
                    };
                    let mut parts = Vec::new();
                    for (k, x) in entries {
                        if let Some(s) = self.json_ser(&value, &k, x, ctx, &inner)? {
                            let sep = if ctx.gap.is_empty() { ":" } else { ": " };
                            parts.push(format!("{}{sep}{s}", quote(&k)));
                        }
                    }
                    if parts.is_empty() {
                        "{}".to_string()
                    } else if ctx.gap.is_empty() {
                        format!("{{{}}}", parts.join(","))
                    } else {
                        format!(
                            "{{\n{inner}{}\n{indent}}}",
                            parts.join(&format!(",\n{inner}"))
                        )
                    }
                };
                ctx.stack.pop();
                Some(out)
            }
        })
    }

    pub(super) fn json_static(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(match name {
            "parse" => {
                let s = self.to_str(&arg(args, 0))?;
                Some(self.json_parse(&s, &arg(args, 1))?)
            }
            "stringify" => Some(
                match self.json_stringify_full(&arg(args, 0), &arg(args, 1), &arg(args, 2))? {
                    Some(s) => V::str(&s),
                    None => V::Undef,
                },
            ),
            _ => None,
        })
    }
}
