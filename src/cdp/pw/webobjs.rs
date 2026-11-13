//! Typed arrays, `TextEncoder`/`TextDecoder`, `crypto`, `Blob`, `Intl`, `CSS` and the `Function` constructor.

use super::bytes::{Elem, View};
use super::eval::*;
use super::host::arg;
use super::value::*;

pub(super) const TYPED: &[&str] = &[
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
    "Float32Array",
    "Float64Array",
    "Float16Array",
    "BigInt64Array",
    "BigUint64Array",
];

/// The bytes of a `Blob`/`File` (its `%blob` part, a `Uint8Array`).
pub(super) fn blob_bytes(v: &V) -> Vec<u8> {
    bytes_of(&v.own("%blob").unwrap_or(V::Undef))
}

/// The bytes of a `BufferSource`: an `ArrayBuffer`, a typed array or a `DataView` (a copy). A plain array of numbers
/// gives its numbers as bytes.
pub(super) fn bytes_of(v: &V) -> Vec<u8> {
    if let Some(view) = super::typed_array::typed_view(v) {
        return view.bytes();
    }
    if let Some(view) = super::array_buffer::data_view(v) {
        return view.bytes();
    }
    if super::array_buffer::is_array_buffer(v) {
        return View::with_store(v, |st| st.data.borrow().clone()).unwrap_or_default();
    }
    v.array_items()
        .unwrap_or_default()
        .iter()
        .map(|x| {
            if let V::Num(n) = x {
                *n as i64 as u8
            } else {
                0
            }
        })
        .collect()
}

impl Interp<'_> {
    /// A `Uint8Array` holding a copy of `b`.
    pub(super) fn bytes_array(&mut self, b: &[u8]) -> V {
        let buf = self.buffer_from_bytes(b.to_vec());
        self.typed_obj(Elem::U8, buf, 0, b.len())
    }

    // ───────────── TextEncoder / TextDecoder / crypto / Blob ─────────────

    pub(super) fn construct_text_codec(&mut self, name: &str, args: &[V]) -> R {
        let o = V::object(vec![]);
        if name == "TextEncoder" {
            o.set_own("%textenc", V::Bool(true));
            o.set_own("encoding", V::str("utf-8"));
        } else {
            o.set_own("%textdec", V::Bool(true));
            let label = match args.first() {
                Some(v) if !matches!(v, V::Undef) => self.to_str(v)?,
                _ => "utf-8".into(),
            };
            let Some(enc) = encoding_for_label(label.trim()) else {
                return throw(self, "RangeError", &format!("Failed to construct 'TextDecoder': The encoding label provided ('{label}') is invalid.")).map(|v| v);
            };
            let opts = arg(args, 1);
            let flag = |k: &str| opts.own(k).is_some_and(|v| v.truthy());
            o.set_own("encoding", V::str(enc));
            o.set_own("fatal", V::Bool(flag("fatal")));
            o.set_own("ignoreBOM", V::Bool(flag("ignoreBOM")));
            o.set_own("%pending", V::array(vec![]));
            o.set_own("%bomdone", V::Bool(false));
        }
        Ok(o)
    }

    pub(super) fn text_codec_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(match name {
            "encode" if this.own("%textenc").is_some() => {
                let s = match args.first() {
                    Some(v) if !matches!(v, V::Undef) => self.to_str(v)?,
                    _ => String::new(),
                };
                Some(self.bytes_array(s.as_bytes()))
            }
            "encodeInto" if this.own("%textenc").is_some() => {
                let s = self.to_str(&arg(args, 0))?;
                let target = arg(args, 1);
                let (mut read, mut written) = (0usize, 0usize);
                if let Some(view) = super::typed_array::typed_view(&target) {
                    for ch in s.chars() {
                        let mut buf = [0u8; 4];
                        let enc = ch.encode_utf8(&mut buf).as_bytes();
                        if written + enc.len() > view.length() {
                            break;
                        }
                        for (i, b) in enc.iter().enumerate() {
                            view.set_bits(written + i, u64::from(*b));
                        }
                        written += enc.len();
                        read += ch.len_utf16();
                    }
                }
                Some(V::object(vec![
                    ("read", V::Num(read as f64)),
                    ("written", V::Num(written as f64)),
                ]))
            }
            "decode" if this.own("%textdec").is_some() => {
                let a0 = arg(args, 0);
                let src = a0;
                let stream = arg(args, 1).own("stream").is_some_and(|v| v.truthy());
                let fatal = this.own("fatal").is_some_and(|v| v.truthy());
                let ignore_bom = this.own("ignoreBOM").is_some_and(|v| v.truthy());
                let enc = match this.own("encoding") {
                    Some(V::Str(e)) => e.to_string(),
                    _ => "utf-8".into(),
                };
                let mut bytes = this
                    .own("%pending")
                    .map(|p| bytes_of(&p))
                    .unwrap_or_default();
                bytes.extend(bytes_of(&src));
                let mut pending = Vec::new();
                let text = match decode_bytes(&enc, &bytes, stream, fatal, &mut pending) {
                    Ok(t) => t,
                    Err(()) if fatal => {
                        this.set_own("%pending", V::array(vec![]));
                        return self
                            .type_error("The encoded data was not valid for encoding utf-8")
                            .map(Some);
                    }
                    Err(()) => String::from_utf8_lossy(&bytes).into_owned(),
                };
                this.set_own("%pending", self.bytes_array(&pending));
                let first = !matches!(this.own("%bomdone"), Some(V::Bool(true)));
                let mut out = text;
                if first && !out.is_empty() {
                    if !ignore_bom && enc.starts_with("utf") {
                        if let Some(rest) = out.strip_prefix('\u{feff}') {
                            out = rest.to_string();
                        }
                    }
                    this.set_own("%bomdone", V::Bool(stream));
                } else if !stream {
                    this.set_own("%bomdone", V::Bool(false));
                }
                Some(V::str(&out))
            }
            _ => None,
        })
    }

    pub(super) fn crypto_static(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "getRandomValues" => {
                let a0 = arg(args, 0);
                // integer element types only (the spec's TypeMismatchError otherwise), at most 65536 bytes per call
                let Some(view) = super::typed_array::typed_view(&a0)
                    .filter(|v| !matches!(v.elem, Elem::F16 | Elem::F32 | Elem::F64 | Elem::U8C))
                else {
                    return throw(
                        self,
                        "TypeMismatchError",
                        "The data argument must be an integer-type TypedArray",
                    )
                    .map(Some);
                };
                let n = view.length() * view.elem.size();
                if n > 65536 {
                    return throw(self, "QuotaExceededError", "The ArrayBufferView's byte length exceeds the number of bytes of entropy available").map(Some);
                }
                let mut random = Vec::with_capacity(n);
                while random.len() < n {
                    use std::hash::{BuildHasher, Hasher};
                    random.extend(
                        std::collections::hash_map::RandomState::new()
                            .build_hasher()
                            .finish()
                            .to_le_bytes(),
                    );
                }
                for i in 0..view.length() {
                    let mut chunk = [0u8; 8];
                    chunk[..view.elem.size()]
                        .copy_from_slice(&random[i * view.elem.size()..(i + 1) * view.elem.size()]);
                    view.set_bits(i, u64::from_le_bytes(chunk));
                }
                a0
            }
            "randomUUID" => {
                use std::hash::{BuildHasher, Hasher};
                let mut b = [0u8; 16];
                for chunk in b.chunks_mut(8) {
                    let r = std::collections::hash_map::RandomState::new()
                        .build_hasher()
                        .finish()
                        .to_le_bytes();
                    chunk.copy_from_slice(&r[..chunk.len()]);
                }
                b[6] = (b[6] & 0x0f) | 0x40;
                b[8] = (b[8] & 0x3f) | 0x80;
                let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
                V::str(&format!(
                    "{}-{}-{}-{}-{}",
                    &h[0..8],
                    &h[8..12],
                    &h[12..16],
                    &h[16..20],
                    &h[20..32]
                ))
            }
            _ => return Ok(None),
        }))
    }

    pub(super) fn construct_blob(&mut self, name: &str, args: &[V]) -> R {
        let mut bytes: Vec<u8> = Vec::new();
        let (parts, opts) = if name == "File" {
            (arg(args, 0), arg(args, 2))
        } else {
            (arg(args, 0), arg(args, 1))
        };
        if !matches!(parts, V::Undef) {
            for p in self.iterate(&parts)? {
                if p.own("%blob").is_some() {
                    bytes.extend(bytes_of(&p.own("%blob").unwrap_or(V::Undef)));
                } else if super::typed_array::typed_view(&p).is_some()
                    || super::array_buffer::is_array_buffer(&p)
                    || super::array_buffer::data_view(&p).is_some()
                {
                    bytes.extend(bytes_of(&p));
                } else {
                    bytes.extend(self.to_str(&p)?.into_bytes());
                }
            }
        }
        let ty = match opts.own("type") {
            Some(t) => self.to_str(&t)?.to_ascii_lowercase(),
            None => String::new(),
        };
        let b = V::object(vec![]);
        let data = self.bytes_array(&bytes);
        b.set_own("%blob", data);
        b.set_own("size", V::Num(bytes.len() as f64));
        b.set_own("type", V::str(&ty));
        if name == "File" {
            let n = self.to_str(&arg(args, 1))?;
            b.set_own("name", V::str(&n));
            b.set_own("lastModified", V::Num(self.wall_ms().floor()));
        }
        Ok(b)
    }

    pub(super) fn blob_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let bytes = bytes_of(&this.own("%blob").unwrap_or(V::Undef));
        Ok(Some(match name {
            "text" => {
                let s = V::str(&String::from_utf8_lossy(&bytes));
                self.promise_resolved(s)
            }
            "arrayBuffer" => {
                let b = self.buffer_from_bytes(bytes.clone());
                self.promise_resolved(b)
            }
            "bytes" => {
                let a = self.bytes_array(&bytes);
                self.promise_resolved(a)
            }
            "slice" => {
                let len = bytes.len() as f64;
                let norm = |me: &mut Self, v: Option<&V>, d: f64| -> R<f64> {
                    Ok(match v {
                        Some(v) if !matches!(v, V::Undef) => {
                            let n = me.to_num(v)?;
                            if n < 0.0 {
                                (len + n).max(0.0)
                            } else {
                                n.min(len)
                            }
                        }
                        _ => d,
                    })
                };
                let s = norm(self, args.first(), 0.0)? as usize;
                let e = norm(self, args.get(1), len)? as usize;
                let part = self.bytes_array(&bytes[s.min(e)..e]);
                let nb = self.construct_blob("Blob", &[V::array(vec![part])])?;
                if let Some(t) = args.get(2) {
                    let t = self.to_str(t)?;
                    nb.set_own("type", V::str(&t));
                }
                nb
            }
            _ => return Ok(None),
        }))
    }

    // ───────────── pseudo-element styles ─────────────

    /// `getComputedStyle(el, '::before')`: the `content` and other declarations of the rules that target the pseudo-element.
    pub(super) fn pseudo_element_style(&mut self, el: usize, pseudo: &str) -> V {
        use crate::css::selector as sel;
        let want = pseudo.trim_start_matches(':').to_ascii_lowercase();
        let css: String = self
            .with_doc(|d| {
                let mut out = String::new();
                if let Some(root) = d.document_element {
                    d.walk_children(root, &mut |idx, e| {
                        if e.tag_name.eq_ignore_ascii_case("style") {
                            out.push_str(&d.inner_text(idx));
                            out.push('\n');
                        }
                    });
                }
                out
            })
            .unwrap_or_default();
        // strip comments
        let mut text = String::new();
        let mut rest = css.as_str();
        while let Some(p) = rest.find("/*") {
            text.push_str(&rest[..p]);
            rest = match rest[p + 2..].find("*/") {
                Some(e) => &rest[p + 2 + e + 2..],
                None => "",
            };
        }
        text.push_str(rest);
        let mut hits: Vec<((u32, u32, u32), usize, Vec<(String, String)>)> = Vec::new();
        let b = text.as_bytes();
        let (mut i, mut order) = (0usize, 0usize);
        while i < b.len() {
            let Some(open) = text[i..].find('{').map(|p| i + p) else {
                break;
            };
            let head = text[i..open].trim().to_string();
            let mut depth = 0;
            let mut j = open;
            while j < b.len() {
                match b[j] {
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            let body = text[open + 1..j.min(text.len())].to_string();
            i = (j + 1).min(b.len());
            if head.starts_with('@') {
                continue;
            }
            for member in head.split(',') {
                let m = member.trim();
                let lower = m.to_ascii_lowercase();
                let stripped = [format!("::{want}"), format!(":{want}")]
                    .iter()
                    .find_map(|suf| {
                        lower
                            .strip_suffix(suf.as_str())
                            .map(|_| m[..m.len() - suf.len()].to_string())
                    });
                let Some(base) = stripped else { continue };
                let base = if base.trim().is_empty() {
                    "*".to_string()
                } else {
                    base
                };
                let (list, _) = sel::parse_selector_list_checked(&base);
                for s in list {
                    let matched = self
                        .with_doc(|d| sel::selector_matches(d, el, &s))
                        .unwrap_or(false);
                    if matched {
                        let sp = s.specificity();
                        let decls: Vec<(String, String)> = body
                            .split(';')
                            .filter_map(|d| d.split_once(':'))
                            .map(|(k, v)| {
                                (
                                    k.trim().to_ascii_lowercase(),
                                    v.trim().trim_end_matches("!important").trim().to_string(),
                                )
                            })
                            .collect();
                        hits.push(((sp.0, sp.1, sp.2), order, decls));
                    }
                }
            }
            order += 1;
        }
        hits.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut props: Vec<(String, String)> = Vec::new();
        for (_, _, decls) in hits {
            for (k, v) in decls {
                props.retain(|(pk, _)| *pk != k);
                props.push((k, v));
            }
        }
        let o = V::object(vec![("%pseudostyle", V::Bool(true))]);
        let mut content = "none".to_string();
        for (k, v) in &props {
            let val = if k == "content" {
                let t = v.trim();
                let attr_val = t
                    .strip_prefix("attr(")
                    .and_then(|r| r.strip_suffix(')'))
                    .map(|n| {
                        let n = n.trim().to_ascii_lowercase();
                        self.attr(el, &n).unwrap_or_default()
                    });
                if let Some(a) = attr_val {
                    format!("\"{a}\"")
                } else if (t.starts_with('\'') && t.ends_with('\'')
                    || t.starts_with('"') && t.ends_with('"'))
                    && t.len() >= 2
                {
                    format!("\"{}\"", &t[1..t.len() - 1])
                } else {
                    t.to_string()
                }
            } else {
                v.clone()
            };
            if k == "content" {
                content = val.clone();
            }
            let camel: String = {
                let mut c = String::new();
                let mut up = false;
                for ch in k.chars() {
                    if ch == '-' {
                        up = true;
                    } else if up {
                        c.push(ch.to_ascii_uppercase());
                        up = false;
                    } else {
                        c.push(ch);
                    }
                }
                c
            };
            o.set_own(&camel, V::str(&val));
            o.set_own(&format!("%p:{k}"), V::str(&val));
        }
        o.set_own("content", V::str(&content));
        o.set_own("%p:content", V::str(&content));
        let el_style = self.computed(el);
        for prop in [
            "color",
            "display",
            "font-size",
            "font-weight",
            "background-color",
        ] {
            if !props.iter().any(|(k, _)| k == prop) {
                // `display` is not inherited: a pseudo-element without its own is `inline`.
                let v = if prop == "display" {
                    "inline".to_string()
                } else {
                    crate::css::initial::value_of(&el_style, prop).unwrap_or_default()
                };
                let camel = match prop {
                    "font-size" => "fontSize",
                    "font-weight" => "fontWeight",
                    "background-color" => "backgroundColor",
                    p => p,
                };
                o.set_own(camel, V::str(&v));
                o.set_own(&format!("%p:{prop}"), V::str(&v));
            }
        }
        o
    }

    pub(super) fn pseudo_style_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(match name {
            "getPropertyValue" => {
                let k = self.to_str(&arg(args, 0))?.to_ascii_lowercase();
                Some(this.own(&format!("%p:{k}")).unwrap_or(V::str("")))
            }
            _ => None,
        })
    }

    // ───────────── geometry ─────────────

    pub(super) fn construct_dom_rect(&mut self, args: &[V]) -> R {
        let mut n = [0.0f64; 4];
        for (i, slot) in n.iter_mut().enumerate() {
            if let Some(v) = args.get(i) {
                *slot = self.to_num(v)?;
            }
        }
        let [x, y, w, h] = n;
        Ok(V::object(vec![
            ("x", V::Num(x)),
            ("y", V::Num(y)),
            ("width", V::Num(w)),
            ("height", V::Num(h)),
            ("top", V::Num(y.min(y + h))),
            ("left", V::Num(x.min(x + w))),
            ("right", V::Num(x.max(x + w))),
            ("bottom", V::Num(y.max(y + h))),
        ]))
    }

    pub(super) fn construct_dom_point(&mut self, args: &[V]) -> R {
        let mut n = [0.0, 0.0, 0.0, 1.0f64];
        for (i, slot) in n.iter_mut().enumerate() {
            if let Some(v) = args.get(i).filter(|v| !matches!(v, V::Undef)) {
                *slot = self.to_num(v)?;
            }
        }
        Ok(V::object(vec![
            ("x", V::Num(n[0])),
            ("y", V::Num(n[1])),
            ("z", V::Num(n[2])),
            ("w", V::Num(n[3])),
        ]))
    }

    // ───────────── Function constructor ─────────────

    pub(super) fn construct_function(&mut self, args: &[V]) -> R {
        let mut params: Vec<String> = Vec::new();
        for a in args.iter().take(args.len().saturating_sub(1)) {
            params.push(self.to_str(a)?);
        }
        let body = match args.last() {
            Some(b) => self.to_str(b)?,
            None => String::new(),
        };
        let src = format!(
            "(function anonymous({}\n) {{\n{}\n}})",
            params.join(","),
            body
        );
        let scope = self.global.clone();
        let parsed = super::parse::parse_expression(&src);
        self.w().script_log.push((body, parsed.is_ok()));
        match parsed {
            Ok(expr) => self.eval(&expr, &scope),
            Err(e) => throw(self, "SyntaxError", &e.to_string()),
        }
    }

    // ───────────── CSS ─────────────

    pub(super) fn css_static(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "registerProperty" => {
                let spec = arg(args, 0);
                if !matches!(spec.own("name"), Some(V::Str(n)) if n.starts_with("--")) {
                    return throw(self, "TypeError", "Failed to execute 'registerProperty' on 'CSS': The name provided is not a custom property name.").map(Some);
                }
                let name = self.to_str(&spec.own("name").unwrap_or(V::Undef))?;
                let syntax = match spec.own("syntax") {
                    Some(s) => self.to_str(&s)?,
                    None => "*".into(),
                };
                let inherits = spec.own("inherits").is_some_and(|v| v.truthy());
                let initial = match spec.own("initialValue") {
                    Some(v) if !matches!(v, V::Undef) => Some(self.to_str(&v)?),
                    _ => None,
                };
                if syntax != "*" && initial.is_none() {
                    return throw(self, "SyntaxError", "Failed to execute 'registerProperty' on 'CSS': An initial value must be provided if the syntax is not '*'").map(Some);
                }
                let exists = self
                    .with_doc(|d| d.registered_props.iter().any(|p| p.name == name))
                    .unwrap_or(false);
                if exists {
                    return throw(self, "InvalidModificationError", "Failed to execute 'registerProperty' on 'CSS': The name provided has already been registered.").map(Some);
                }
                self.mutate(|d| {
                    d.registered_props.push(crate::css::PropertyDef {
                        name,
                        syntax,
                        inherits,
                        initial,
                    })
                });
                V::Undef
            }
            "supports" => {
                let (prop, val) = if args.len() >= 2 {
                    (self.to_str(&args[0])?, self.to_str(&args[1])?)
                } else {
                    let cond = self.to_str(&arg(args, 0))?;
                    let cond = cond
                        .trim()
                        .trim_start_matches('(')
                        .trim_end_matches(')')
                        .to_string();
                    match cond.split_once(':') {
                        Some((p, v)) => (p.trim().to_string(), v.trim().to_string()),
                        None => return Ok(Some(V::Bool(false))),
                    }
                };
                let p = prop.to_ascii_lowercase();
                let known = crate::css::initial::INITIAL.iter().any(|(k, _)| *k == p)
                    || p.starts_with("--")
                    || matches!(
                        p.as_str(),
                        "display"
                            | "color"
                            | "margin"
                            | "padding"
                            | "border"
                            | "background"
                            | "font"
                            | "flex"
                            | "grid"
                            | "gap"
                            | "transition"
                            | "animation"
                            | "overflow"
                            | "outline"
                            | "inset"
                            | "place-items"
                            | "place-content"
                    );
                V::Bool(known && !val.trim().is_empty() && val.trim() != "invalid")
            }
            "escape" => {
                let s = self.to_str(&arg(args, 0))?;
                let mut out = String::new();
                for (i, c) in s.chars().enumerate() {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' || (c as u32) >= 0x80 {
                        if i == 0 && c.is_ascii_digit() {
                            out.push_str(&format!("\\{:x} ", c as u32));
                        } else {
                            out.push(c);
                        }
                    } else if c == '\0' {
                        out.push('\u{fffd}');
                    } else if (c as u32) < 0x20 || c as u32 == 0x7f {
                        out.push_str(&format!("\\{:x} ", c as u32));
                    } else {
                        out.push('\\');
                        out.push(c);
                    }
                }
                V::str(&out)
            }
            _ => return Ok(None),
        }))
    }

    // ───────────── Intl ─────────────

    pub(super) fn construct_intl(&mut self, kind: &str, args: &[V]) -> R {
        let o = V::object(vec![]);
        o.set_own("%intl", V::str(kind));
        let loc = match args.first() {
            Some(V::Str(s)) => s.to_string(),
            Some(a) if a.is_array() => match a.array_items().and_then(|v| v.into_iter().next()) {
                Some(V::Str(s)) => s.to_string(),
                _ => "en-US".into(),
            },
            _ => "en-US".into(),
        };
        o.set_own("%locale", V::str(&loc));
        o.set_own("%opts", arg(args, 1));
        Ok(o)
    }

    pub(super) fn intl_static(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(match name {
            "getCanonicalLocales" => {
                let a0 = arg(args, 0);
                let list = if a0.is_array() {
                    self.iterate(&a0)?
                } else if matches!(a0, V::Undef) {
                    vec![]
                } else {
                    vec![a0]
                };
                Some(V::array(list))
            }
            "supportedValuesOf" => Some(V::array(vec![])),
            _ => None,
        })
    }

    pub(super) fn intl_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let Some(V::Str(kind)) = this.own("%intl") else {
            return Ok(None);
        };
        let opts = this.own("%opts").unwrap_or(V::Undef);
        let loc = this.own("%locale").map_or("en-US".into(), |v| {
            if let V::Str(s) = v {
                s.to_string()
            } else {
                "en-US".into()
            }
        });
        Ok(Some(match (&*kind, name) {
            ("NumberFormat", "format") => {
                let n = self.to_num(&arg(args, 0))?;
                V::str(&self.format_number_with(n, &opts)?)
            }
            ("NumberFormat", "formatToParts") => {
                let n = self.to_num(&arg(args, 0))?;
                let s = self.format_number_with(n, &opts)?;
                V::array(vec![V::object(vec![
                    ("type", V::str("literal")),
                    ("value", V::str(&s)),
                ])])
            }
            ("DateTimeFormat", "format") => {
                let d = arg(args, 0);
                let ms = match d.own("%date") {
                    Some(V::Num(n)) => n,
                    _ if matches!(d, V::Undef) => self.wall_ms(),
                    _ => self.to_num(&d)?,
                };
                V::str(&Self::format_date_en(ms, &opts, self)?)
            }
            ("Collator", "compare") => {
                let (a, b) = (self.to_str(&arg(args, 0))?, self.to_str(&arg(args, 1))?);
                let numeric = opts.own("numeric").is_some_and(|v| v.truthy());
                let base = opts
                    .own("sensitivity")
                    .is_some_and(|v| matches!(v, V::Str(s) if &*s == "base" || &*s == "accent"));
                let (a, b) = if base {
                    (a.to_lowercase(), b.to_lowercase())
                } else {
                    (a, b)
                };
                let ord = if numeric {
                    natural_cmp(&a, &b)
                } else {
                    locale_cmp(&a, &b)
                };
                V::Num(ord as i32 as f64)
            }
            ("PluralRules", "select") => {
                let n = self.to_num(&arg(args, 0))?;
                let ordinal = opts
                    .own("type")
                    .is_some_and(|v| matches!(v, V::Str(s) if &*s == "ordinal"));
                let r = if ordinal {
                    let (m10, m100) = (n % 10.0, n % 100.0);
                    if m10 == 1.0 && m100 != 11.0 {
                        "one"
                    } else if m10 == 2.0 && m100 != 12.0 {
                        "two"
                    } else if m10 == 3.0 && m100 != 13.0 {
                        "few"
                    } else {
                        "other"
                    }
                } else if n == 1.0 {
                    "one"
                } else {
                    "other"
                };
                V::str(r)
            }
            ("RelativeTimeFormat", "format") => {
                let n = self.to_num(&arg(args, 0))?;
                let unit = self.to_str(&arg(args, 1))?;
                let unit = unit.trim_end_matches('s').to_string();
                let auto = opts
                    .own("numeric")
                    .is_some_and(|v| matches!(v, V::Str(s) if &*s == "auto"));
                if auto && n == 0.0 {
                    V::str(&match &*unit {
                        "day" => "today".to_string(),
                        u => format!("this {u}"),
                    })
                } else if auto && n == 1.0 && unit == "day" {
                    V::str("tomorrow")
                } else if auto && n == -1.0 && unit == "day" {
                    V::str("yesterday")
                } else {
                    let a = n.abs();
                    let u = if a == 1.0 {
                        unit.clone()
                    } else {
                        format!("{unit}s")
                    };
                    let num = super::globals::format_number_en(a, 0, 3, true, "decimal", "", false);
                    V::str(&if n < 0.0 || (n == 0.0 && n.is_sign_negative()) {
                        format!("{num} {u} ago")
                    } else {
                        format!("in {num} {u}")
                    })
                }
            }
            ("DurationFormat", "format") => V::str(&self.duration_format(&opts, args)?),
            ("ListFormat", "format") => {
                let items: Vec<String> = {
                    let mut v = Vec::new();
                    for x in self.iterate(&arg(args, 0))? {
                        v.push(self.to_str(&x)?);
                    }
                    v
                };
                let word = match opts.own("type") {
                    Some(V::Str(t)) if &*t == "disjunction" => "or",
                    _ => "and",
                };
                V::str(&match items.len() {
                    0 => String::new(),
                    1 => items[0].clone(),
                    2 => format!("{} {word} {}", items[0], items[1]),
                    n => format!("{}, {word} {}", items[..n - 1].join(", "), items[n - 1]),
                })
            }
            ("Segmenter", "segment") => {
                let s = self.to_str(&arg(args, 0))?;
                let gran = match opts.own("granularity") {
                    Some(V::Str(g)) => g.to_string(),
                    _ => "grapheme".into(),
                };
                let mut segs: Vec<V> = Vec::new();
                let mut idx = 0usize;
                if gran == "word" {
                    let mut cur = String::new();
                    let mut cur_word = false;
                    let mut start = 0usize;
                    for c in s.chars() {
                        let w = c.is_alphanumeric() || c == '\'';
                        if !cur.is_empty() && (w != cur_word || !w) {
                            segs.push(seg_obj(&cur, start, Some(cur_word)));
                            start = idx;
                            cur.clear();
                        }
                        cur.push(c);
                        cur_word = w;
                        idx += c.len_utf16();
                    }
                    if !cur.is_empty() {
                        segs.push(seg_obj(&cur, start, Some(cur_word)));
                    }
                } else {
                    for c in s.chars() {
                        let is_mark = ('\u{300}'..='\u{36f}').contains(&c)
                            || c == '\u{200d}'
                            || ('\u{fe00}'..='\u{fe0f}').contains(&c);
                        if is_mark && !segs.is_empty() {
                            if let Some(V::Str(prev)) = segs.last().and_then(|p| p.own("segment")) {
                                let start = segs
                                    .last()
                                    .and_then(|p| p.own("index"))
                                    .map_or(0, |v| if let V::Num(n) = v { n as usize } else { 0 });
                                let joined = format!("{prev}{c}");
                                segs.pop();
                                segs.push(seg_obj(&joined, start, None));
                                idx += c.len_utf16();
                                continue;
                            }
                        }
                        segs.push(seg_obj(&c.to_string(), idx, None));
                        idx += c.len_utf16();
                    }
                }
                V::array(segs)
            }
            (_, "resolvedOptions") => {
                let o = V::object(vec![("locale", V::str(&loc))]);
                if &*kind == "DateTimeFormat" {
                    o.set_own("timeZone", V::str("UTC"));
                    o.set_own("calendar", V::str("gregory"));
                    o.set_own("numberingSystem", V::str("latn"));
                }
                if let V::Obj(_) = &opts {
                    for (k, v) in self.own_entries(&opts) {
                        o.set_own(&k, v);
                    }
                }
                o
            }
            _ => return Ok(None),
        }))
    }

    fn format_date_en(ms: f64, opts: &V, me: &mut Self) -> R<String> {
        let days = (ms / 86_400_000.0).floor();
        let rem = ms - days * 86_400_000.0;
        let (y, m, d) = civil_from_days(days as i64);
        let (hh, mm, ss) = (
            (rem / 3_600_000.0) as i64,
            ((rem % 3_600_000.0) / 60_000.0) as i64,
            ((rem % 60_000.0) / 1000.0) as i64,
        );
        let get = |me: &mut Self, k: &str| -> R<Option<String>> {
            match opts.own(k) {
                Some(v) if !matches!(v, V::Undef) => Ok(Some(me.to_str(&v)?)),
                _ => Ok(None),
            }
        };
        const MONTHS: [&str; 12] = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        let month_style = get(me, "month")?;
        let year_style = get(me, "year")?;
        let day_style = get(me, "day")?;
        let hour = get(me, "hour")?;
        let date_style = get(me, "dateStyle")?;
        let time_style = get(me, "timeStyle")?;
        let weekday = get(me, "weekday")?;
        if month_style.is_none()
            && year_style.is_none()
            && day_style.is_none()
            && hour.is_none()
            && date_style.is_none()
            && time_style.is_none()
            && weekday.is_none()
        {
            return Ok(format!("{m}/{d}/{y}"));
        }
        let mut parts: Vec<String> = Vec::new();
        let mname = MONTHS[(m - 1) as usize];
        let wd_names = [
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
        ];
        let wd = wd_names[(days as i64).rem_euclid(7) as usize];
        let mut date_part = String::new();
        match (date_style.as_deref(), month_style.as_deref()) {
            (Some("full"), _) => date_part = format!("{wd}, {mname} {d}, {y}"),
            (Some("long"), _) => date_part = format!("{mname} {d}, {y}"),
            (Some("medium"), _) => date_part = format!("{} {d}, {y}", &mname[..3]),
            (Some(_), _) => date_part = format!("{m}/{d}/{y}"),
            (None, Some("long")) => {
                date_part = format!(
                    "{mname}{}{}",
                    day_style
                        .as_ref()
                        .map_or(String::new(), |_| format!(" {d}")),
                    year_style
                        .as_ref()
                        .map_or(String::new(), |_| format!(", {y}"))
                )
            }
            (None, Some("short")) => {
                date_part = format!(
                    "{}{}{}",
                    &mname[..3],
                    day_style
                        .as_ref()
                        .map_or(String::new(), |_| format!(" {d}")),
                    year_style
                        .as_ref()
                        .map_or(String::new(), |_| format!(", {y}"))
                )
            }
            (None, Some(_)) | (None, None)
                if month_style.is_some() || year_style.is_some() || day_style.is_some() =>
            {
                let mut seg = Vec::new();
                if month_style.is_some() {
                    seg.push(if month_style.as_deref() == Some("2-digit") {
                        format!("{m:02}")
                    } else {
                        m.to_string()
                    });
                }
                if day_style.is_some() {
                    seg.push(if day_style.as_deref() == Some("2-digit") {
                        format!("{d:02}")
                    } else {
                        d.to_string()
                    });
                }
                if year_style.is_some() {
                    seg.push(if year_style.as_deref() == Some("2-digit") {
                        format!("{:02}", y % 100)
                    } else {
                        y.to_string()
                    });
                }
                date_part = seg.join("/");
            }
            _ => {}
        }
        if weekday.is_some() && date_style.is_none() {
            date_part = if date_part.is_empty() {
                wd.to_string()
            } else {
                format!("{wd}, {date_part}")
            };
        }
        if !date_part.is_empty() {
            parts.push(date_part);
        }
        if hour.is_some() || time_style.is_some() {
            let h12 = if hh % 12 == 0 { 12 } else { hh % 12 };
            let ap = if hh < 12 { "AM" } else { "PM" };
            let with_sec = time_style.is_some() || get(me, "second")?.is_some();
            parts.push(if with_sec {
                format!("{h12}:{mm:02}:{ss:02} {ap}")
            } else {
                format!("{h12}:{mm:02} {ap}")
            });
        }
        Ok(parts.join(if date_style.is_some() && time_style.is_some() {
            " at "
        } else {
            ", "
        }))
    }
}

fn seg_obj(s: &str, idx: usize, word: Option<bool>) -> V {
    let o = V::object(vec![("segment", V::str(s)), ("index", V::Num(idx as f64))]);
    if let Some(w) = word {
        o.set_own("isWordLike", V::Bool(w));
    }
    o
}

/// Days since 1970-01-01 → (year, month, day).
pub(super) fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Locale-ish order: case-insensitive first, lowercase before uppercase on ties.
pub(super) fn locale_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (la, lb) = (a.to_lowercase(), b.to_lowercase());
    la.cmp(&lb).then_with(|| b.cmp(a))
}

fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(char::is_ascii_digit) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(char::is_ascii_digit) {
                    nb.push(c);
                    bi.next();
                }
                let (x, y): (u128, u128) = (na.parse().unwrap_or(0), nb.parse().unwrap_or(0));
                if x != y {
                    return x.cmp(&y);
                }
            }
            (Some(x), Some(y)) => {
                let o = x
                    .to_lowercase()
                    .collect::<String>()
                    .cmp(&y.to_lowercase().collect::<String>());
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

/// WHATWG Encoding label → canonical encoding name.
fn encoding_for_label(l: &str) -> Option<&'static str> {
    let l = l.to_ascii_lowercase();
    Some(match l.as_str() {
        "utf-8" | "utf8" | "unicode-1-1-utf-8" | "unicode11utf8" | "unicode20utf8"
        | "x-unicode20utf8" => "utf-8",
        "utf-16le" | "utf-16" | "ucs-2" | "unicode" | "csunicode" | "iso-10646-ucs-2"
        | "unicodefeff" => "utf-16le",
        "utf-16be" | "unicodefffe" => "utf-16be",
        "ascii" | "us-ascii" | "iso-8859-1" | "iso8859-1" | "iso_8859-1" | "iso-ir-100" | "l1"
        | "latin1" | "cp1252" | "windows-1252" | "x-cp1252" | "ansi_x3.4-1968" | "cp819"
        | "csisolatin1" | "ibm819" | "iso88591" | "iso_8859-1:1987" | "isoir100" => "windows-1252",
        "gbk" | "gb2312" | "chinese" | "csgb2312" | "csiso58gb231280" | "gb_2312"
        | "gb_2312-80" | "iso-ir-58" | "x-gbk" => "gbk",
        "gb18030" => "gb18030",
        "big5" | "big5-hkscs" | "cn-big5" | "csbig5" | "x-x-big5" => "big5",
        "shift_jis" | "shift-jis" | "sjis" | "ms_kanji" | "csshiftjis" | "windows-31j"
        | "x-sjis" => "shift_jis",
        "euc-jp" | "cseucpkdfmtjapanese" | "x-euc-jp" => "euc-jp",
        "euc-kr" | "korean" | "ks_c_5601-1987" | "windows-949" | "csksc56011987" => "euc-kr",
        "iso-8859-2" | "latin2" | "l2" => "iso-8859-2",
        "iso-8859-15" | "latin9" | "l9" => "iso-8859-15",
        "windows-1251" | "cp1251" | "x-cp1251" => "windows-1251",
        "koi8-r" | "koi8" | "koi" => "koi8-r",
        _ => return None,
    })
}

const CP1252_HIGH: [u32; 32] = [
    0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
];

/// Decode `bytes` as `enc`. Bytes of an incomplete trailing sequence go to `pending` when `stream`. `Err` is a fatal error.
fn decode_bytes(
    enc: &str,
    bytes: &[u8],
    stream: bool,
    fatal: bool,
    pending: &mut Vec<u8>,
) -> Result<String, ()> {
    match enc {
        "windows-1252" => Ok(bytes
            .iter()
            .map(|&b| {
                if (0x80..0xA0).contains(&b) {
                    char::from_u32(CP1252_HIGH[(b - 0x80) as usize]).unwrap_or('\u{fffd}')
                } else {
                    b as char
                }
            })
            .collect()),
        "utf-16le" | "utf-16be" => {
            let le = enc == "utf-16le";
            let even = bytes.len() & !1;
            if bytes.len() > even {
                if stream {
                    pending.extend_from_slice(&bytes[even..]);
                }
            }
            let units: Vec<u16> = bytes[..even]
                .chunks(2)
                .map(|c| {
                    if le {
                        u16::from_le_bytes([c[0], c[1]])
                    } else {
                        u16::from_be_bytes([c[0], c[1]])
                    }
                })
                .collect();
            let mut out = String::new();
            for r in char::decode_utf16(units) {
                out.push(r.unwrap_or('\u{fffd}'));
            }
            if bytes.len() > even && !stream {
                if fatal {
                    return Err(());
                }
                out.push('\u{fffd}');
            }
            Ok(out)
        }
        _ => {
            let mut out = String::new();
            let mut rest = bytes;
            loop {
                match std::str::from_utf8(rest) {
                    Ok(s) => {
                        out.push_str(s);
                        return Ok(out);
                    }
                    Err(e) => {
                        let (good, bad) = rest.split_at(e.valid_up_to());
                        out.push_str(std::str::from_utf8(good).unwrap_or(""));
                        match e.error_len() {
                            Some(n) => {
                                if fatal {
                                    return Err(());
                                }
                                out.push('\u{fffd}');
                                rest = &bad[n..];
                            }
                            None if stream => {
                                pending.extend_from_slice(bad);
                                return Ok(out);
                            }
                            None => {
                                if fatal {
                                    return Err(());
                                }
                                out.push('\u{fffd}');
                                return Ok(out);
                            }
                        }
                    }
                }
            }
        }
    }
}
