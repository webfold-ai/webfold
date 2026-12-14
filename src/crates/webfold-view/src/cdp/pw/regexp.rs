//! `RegExp` objects and the string methods that take one, over the engine in `jsre.rs`.

use super::eval::*;
use super::host::arg;
use super::jsre::{Caps, JsRegex};
use super::value::*;
use std::rc::Rc;

fn slice(chars: &[char], a: usize, b: usize) -> String {
    chars[a.min(chars.len())..b.min(chars.len())]
        .iter()
        .collect()
}

impl Interp<'_> {
    pub(super) fn make_regex(&mut self, src: &str, flags: &str) -> R {
        for f in flags.chars() {
            if !"dgimsuvy".contains(f) {
                return throw(
                    self,
                    "SyntaxError",
                    &format!("Invalid flags supplied to RegExp constructor '{flags}'"),
                );
            }
        }
        match JsRegex::new(src, flags) {
            Ok(re) => {
                let v = V::Obj(Obj::new(Kind::Regex(Rc::new(re), Rc::from(flags))));
                let o = match &v {
                    V::Obj(o) => o.clone(),
                    _ => return Ok(v),
                };
                let props: Vec<(&str, V)> = vec![
                    ("lastIndex", V::Num(0.0)),
                    ("source", V::str(if src.is_empty() { "(?:)" } else { src })),
                    ("flags", V::str(flags)),
                    ("global", V::Bool(flags.contains('g'))),
                    ("ignoreCase", V::Bool(flags.contains('i'))),
                    ("multiline", V::Bool(flags.contains('m'))),
                    ("sticky", V::Bool(flags.contains('y'))),
                    ("unicode", V::Bool(flags.contains('u'))),
                    ("dotAll", V::Bool(flags.contains('s'))),
                    ("hasIndices", V::Bool(flags.contains('d'))),
                ];
                for (k, x) in props {
                    v.set_own(k, x);
                    o.nonenum.borrow_mut().push(Rc::from(k));
                }
                Ok(v)
            }
            Err(e) => throw(
                self,
                "SyntaxError",
                &format!("Invalid regular expression: /{src}/: {e}"),
            ),
        }
    }

    pub(super) fn regex_of(v: &V) -> Option<(Rc<JsRegex>, Rc<str>)> {
        match v {
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Regex(r, f) => Some((r.clone(), f.clone())),
                _ => None,
            },
            _ => None,
        }
    }

    /// The match array `exec` returns: captures, then `index`, `input` and `groups`.
    fn caps_value(&mut self, re: &JsRegex, chars: &[char], input: &str, caps: &Caps) -> V {
        let items: Vec<V> = caps
            .iter()
            .map(|c| c.map_or(V::Undef, |(a, b)| V::str(&slice(chars, a, b))))
            .collect();
        let arr = V::array(items.clone());
        arr.set_own("index", V::Num(caps[0].map_or(0, |(a, _)| a) as f64));
        arr.set_own("input", V::str(input));
        let groups = if re.names.is_empty() {
            V::Undef
        } else {
            let g = V::object(vec![]);
            for (name, idx) in &re.names {
                g.set_own(name, items.get(*idx).cloned().unwrap_or(V::Undef));
            }
            g
        };
        arr.set_own("groups", groups);
        arr
    }

    /// `JsRegex::exec` under the run's time budget: a pattern that runs past the deadline (a catastrophic backtrack) stops
    /// the run, and every later step of it fails with `Ctl::Abort`.
    pub(super) fn rx_exec(
        &mut self,
        re: &JsRegex,
        chars: &[char],
        start: usize,
        sticky: bool,
    ) -> Option<Caps> {
        if self.aborted() {
            return None;
        }
        let found = re.exec(chars, start, sticky);
        if super::budget::take_regex_stack() {
            super::budget::take_regex_timeout();
            let e = self.make_error("RangeError", "Maximum call stack size exceeded");
            self.deferred = Some(e);
            return None;
        }
        if super::budget::take_regex_timeout() {
            self.trip_budget();
            return None;
        }
        found
    }

    fn last_index(&mut self, rx: &V) -> usize {
        match rx.own("lastIndex") {
            Some(V::Num(n)) if n.is_finite() && n > 0.0 => n as usize,
            _ => 0,
        }
    }

    /// `regex.exec(s)`, honouring `lastIndex` for global and sticky patterns.
    pub(super) fn regex_exec(&mut self, rx: &V, s: &str) -> R {
        let Some((re, flags)) = Self::regex_of(rx) else {
            return Ok(V::Null);
        };
        let (global, sticky) = (flags.contains('g'), flags.contains('y'));
        let chars: Vec<char> = s.chars().collect();
        let start = if global || sticky {
            self.last_index(rx)
        } else {
            0
        };
        if start > chars.len() {
            rx.set_own("lastIndex", V::Num(0.0));
            return Ok(V::Null);
        }
        match self.rx_exec(&re, &chars, start, sticky) {
            Some(caps) => {
                if global || sticky {
                    let end = caps[0].map_or(0, |(_, e)| e);
                    rx.set_own("lastIndex", V::Num(end as f64));
                }
                Ok(self.caps_value(&re, &chars, s, &caps))
            }
            None => {
                if global || sticky {
                    rx.set_own("lastIndex", V::Num(0.0));
                }
                Ok(V::Null)
            }
        }
    }

    pub(super) fn regex_method(&mut self, rx: &V, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "exec" => {
                let s = self.to_str(&arg(args, 0))?;
                self.regex_exec(rx, &s)?
            }
            "test" => {
                let s = self.to_str(&arg(args, 0))?;
                V::Bool(!matches!(self.regex_exec(rx, &s)?, V::Null))
            }
            "toString" => {
                let src = rx
                    .own("source")
                    .map(|v| self.to_str(&v))
                    .transpose()?
                    .unwrap_or_default();
                let flags = rx
                    .own("flags")
                    .map(|v| self.to_str(&v))
                    .transpose()?
                    .unwrap_or_default();
                V::str(&format!("/{src}/{flags}"))
            }
            _ => return Ok(None),
        }))
    }

    /// Every match of `re` in `chars`, stepping past empty matches.
    fn all_matches(
        &mut self,
        re: &JsRegex,
        chars: &[char],
        global: bool,
        sticky: bool,
    ) -> Vec<Caps> {
        let mut out = Vec::new();
        let mut at = 0;
        while at <= chars.len() {
            let Some(caps) = self.rx_exec(re, chars, at, sticky) else {
                break;
            };
            let (s, e) = caps[0].unwrap_or((at, at));
            at = if e == s { e + 1 } else { e };
            out.push(caps);
            if !global {
                break;
            }
        }
        out
    }

    fn expand(tpl: &str, chars: &[char], caps: &Caps, re: &JsRegex) -> String {
        let t: Vec<char> = tpl.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        let (ms, me) = caps[0].unwrap_or((0, 0));
        while i < t.len() {
            if t[i] == '$' && i + 1 < t.len() {
                match t[i + 1] {
                    '$' => {
                        out.push('$');
                        i += 2;
                        continue;
                    }
                    '&' => {
                        out.push_str(&slice(chars, ms, me));
                        i += 2;
                        continue;
                    }
                    '`' => {
                        out.push_str(&slice(chars, 0, ms));
                        i += 2;
                        continue;
                    }
                    '\'' => {
                        out.push_str(&slice(chars, me, chars.len()));
                        i += 2;
                        continue;
                    }
                    '<' if !re.names.is_empty() => {
                        if let Some(close) = t[i + 2..].iter().position(|c| *c == '>') {
                            let name: String = t[i + 2..i + 2 + close].iter().collect();
                            if let Some((_, idx)) = re.names.iter().find(|(n, _)| *n == name) {
                                if let Some(Some((a, b))) = caps.get(*idx) {
                                    out.push_str(&slice(chars, *a, *b));
                                }
                            }
                            i += close + 3;
                            continue;
                        }
                    }
                    d if d.is_ascii_digit() => {
                        let mut n = d.to_digit(10).unwrap_or(0) as usize;
                        let mut used = 2;
                        if let Some(d2) = t.get(i + 2).and_then(|c| c.to_digit(10)) {
                            let two = n * 10 + d2 as usize;
                            if two <= re.groups {
                                n = two;
                                used = 3;
                            }
                        }
                        if n >= 1 && n <= re.groups {
                            if let Some(Some((a, b))) = caps.get(n) {
                                out.push_str(&slice(chars, *a, *b));
                            }
                            i += used;
                            continue;
                        }
                    }
                    _ => {}
                }
            }
            out.push(t[i]);
            i += 1;
        }
        out
    }

    pub(super) fn string_replace(&mut self, s: &Rc<str>, all: bool, args: &[V]) -> R {
        let pat = arg(args, 0);
        let rep = arg(args, 1);
        let chars: Vec<char> = s.chars().collect();
        if let Some((re, flags)) = Self::regex_of(&pat) {
            let global = flags.contains('g');
            if all && !global {
                return self.type_error("replaceAll must be called with a global RegExp");
            }
            let matches = self.all_matches(&re, &chars, global, flags.contains('y'));
            let mut out = String::new();
            let mut last = 0;
            for caps in &matches {
                let (ms, me) = caps[0].unwrap_or((0, 0));
                out.push_str(&slice(&chars, last, ms));
                if rep.is_function() {
                    let mut fargs: Vec<V> = caps
                        .iter()
                        .map(|c| c.map_or(V::Undef, |(a, b)| V::str(&slice(&chars, a, b))))
                        .collect();
                    fargs.push(V::Num(ms as f64));
                    fargs.push(V::Str(s.clone()));
                    if !re.names.is_empty() {
                        let g = V::object(vec![]);
                        for (n, idx) in &re.names {
                            g.set_own(n, fargs.get(*idx).cloned().unwrap_or(V::Undef));
                        }
                        fargs.push(g);
                    }
                    let r = self.call(&rep, V::Undef, fargs)?;
                    out.push_str(&self.to_str(&r)?);
                } else {
                    let t = self.to_str(&rep)?;
                    out.push_str(&Self::expand(&t, &chars, caps, &re));
                }
                last = me;
            }
            out.push_str(&slice(&chars, last, chars.len()));
            if global {
                pat.set_own("lastIndex", V::Num(0.0));
            }
            return Ok(V::str(&out));
        }
        let needle = self.to_str(&pat)?;
        let mut out = String::new();
        let mut rest: &str = s;
        let mut offset = 0usize;
        loop {
            let found = if needle.is_empty() && offset > 0 && rest.is_empty() {
                None
            } else {
                rest.find(&needle)
            };
            let Some(pos) = found else { break };
            out.push_str(&rest[..pos]);
            let at = offset + rest[..pos].chars().count();
            if rep.is_function() {
                let r = self.call(
                    &rep,
                    V::Undef,
                    vec![V::str(&needle), V::Num(at as f64), V::Str(s.clone())],
                )?;
                out.push_str(&self.to_str(&r)?);
            } else {
                let t = self.to_str(&rep)?;
                let caps: Caps = vec![Some((at, at + needle.chars().count()))];
                let fake = JsRegex::new("", "").map_err(|e| Ctl::Unsupported(e))?;
                out.push_str(&Self::expand(&t, &chars, &caps, &fake));
            }
            let adv = pos + needle.len();
            if needle.is_empty() {
                // an empty needle matches between characters
                let mut it = rest[pos..].chars();
                match it.next() {
                    Some(c) => {
                        out.push(c);
                        offset += rest[..pos].chars().count() + 1;
                        rest = &rest[pos + c.len_utf8()..];
                    }
                    None => {
                        rest = "";
                        offset += rest.len();
                    }
                }
            } else {
                offset += rest[..adv].chars().count();
                rest = &rest[adv..];
            }
            if !all {
                break;
            }
        }
        out.push_str(rest);
        Ok(V::str(&out))
    }

    pub(super) fn string_match(&mut self, s: &Rc<str>, name: &str, a0: &V) -> R<Option<V>> {
        let rx = match Self::regex_of(a0) {
            Some(_) => a0.clone(),
            None => {
                let src = if matches!(a0, V::Undef) {
                    String::new()
                } else {
                    self.to_str(a0)?
                };
                self.make_regex(&src, if name == "matchAll" { "g" } else { "" })?
            }
        };
        let Some((re, flags)) = Self::regex_of(&rx) else {
            return Ok(None);
        };
        let chars: Vec<char> = s.chars().collect();
        Ok(Some(match name {
            "search" => self
                .rx_exec(&re, &chars, 0, false)
                .map_or(V::Num(-1.0), |c| V::Num(c[0].map_or(0, |(a, _)| a) as f64)),
            "match" if flags.contains('g') => {
                let ms = self.all_matches(&re, &chars, true, flags.contains('y'));
                rx.set_own("lastIndex", V::Num(0.0));
                if ms.is_empty() {
                    V::Null
                } else {
                    V::array(
                        ms.iter()
                            .map(|c| c[0].map_or(V::Undef, |(a, b)| V::str(&slice(&chars, a, b))))
                            .collect(),
                    )
                }
            }
            "match" => match self.rx_exec(&re, &chars, 0, flags.contains('y')) {
                Some(c) => self.caps_value(&re, &chars, s, &c),
                None => V::Null,
            },
            _ => {
                if !flags.contains('g') {
                    return self
                        .type_error(
                            "String.prototype.matchAll called with a non-global RegExp argument",
                        )
                        .map(Some);
                }
                let ms = self.all_matches(&re, &chars, true, flags.contains('y'));
                V::array(
                    ms.iter()
                        .map(|c| self.caps_value(&re, &chars, s, c))
                        .collect(),
                )
            }
        }))
    }

    /// `str.split(regex, limit)`.
    pub(super) fn regex_split(&mut self, s: &Rc<str>, rx: &V, limit: Option<usize>) -> R {
        let Some((re, _)) = Self::regex_of(rx) else {
            return Ok(V::array(vec![]));
        };
        let chars: Vec<char> = s.chars().collect();
        let mut out: Vec<V> = Vec::new();
        let cap = limit.unwrap_or(usize::MAX);
        if cap == 0 {
            return Ok(V::array(out));
        }
        if chars.is_empty() {
            if self.rx_exec(&re, &chars, 0, true).is_none() {
                out.push(V::Str(s.clone()));
            }
            return Ok(V::array(out));
        }
        let mut p = 0;
        let mut q = 0;
        while q < chars.len() {
            match self.rx_exec(&re, &chars, q, true) {
                None => q += 1,
                Some(caps) => {
                    let e = caps[0].map_or(q, |(_, e)| e).min(chars.len());
                    if e == p {
                        q += 1;
                        continue;
                    }
                    out.push(V::str(&slice(&chars, p, q)));
                    if out.len() >= cap {
                        return Ok(V::array(out));
                    }
                    for c in caps.iter().skip(1) {
                        out.push(c.map_or(V::Undef, |(a, b)| V::str(&slice(&chars, a, b))));
                        if out.len() >= cap {
                            return Ok(V::array(out));
                        }
                    }
                    p = e;
                    q = p;
                }
            }
        }
        out.push(V::str(&slice(&chars, p, chars.len())));
        Ok(V::array(out))
    }
}
