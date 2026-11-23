//! Markup model for the security family: tag scanning, attributes, subresource
//! references, forms, and small string helpers shared by the other modules.

use super::*;

// ---------------------------------------------------------------------------------------------
// Markup model
// ---------------------------------------------------------------------------------------------

/// One markup tag. End tags carry a leading `/` in `name`.
pub(super) struct Elem {
    pub(super) name: String,
    pub(super) raw: String,
    /// Inner text of a `<script>`, empty otherwise.
    pub(super) body: String,
}

/// A page's markup as a flat list of tags, plus a lowercase copy for case-insensitive search.
/// The lowercase copy has the same byte length as the original, so offsets line up.
pub(super) struct Doc {
    pub(super) elems: Vec<Elem>,
    pub(super) lower: String,
}

impl Doc {
    pub(super) fn parse(html: &str) -> Doc {
        let lower = html.to_ascii_lowercase();
        let b = html.as_bytes();
        let mut elems = Vec::new();
        let mut i = 0usize;
        while i < b.len() && elems.len() < MAX_ELEMS {
            if b[i] != b'<' {
                i += 1;
                continue;
            }
            if lower.get(i..i + 4) == Some("<!--") {
                i = lower
                    .get(i + 4..)
                    .and_then(|s| s.find("-->"))
                    .map_or(b.len(), |p| i + 4 + p + 3);
                continue;
            }
            let Some(end) = tag_end(b, i) else { break };
            let is_end = b.get(i + 1) == Some(&b'/');
            let name_at = if is_end { i + 2 } else { i + 1 };
            let name: String = lower
                .get(name_at..end)
                .unwrap_or("")
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
                i += 1;
                continue;
            }
            let raw = html.get(i..=end).unwrap_or("").to_string();
            i = end + 1;
            let mut body = String::new();
            if !is_end && !raw.ends_with("/>") && (name == "script" || name == "style") {
                let close_tag = if name == "script" {
                    "</script"
                } else {
                    "</style"
                };
                let close = lower
                    .get(i..)
                    .and_then(|s| s.find(close_tag))
                    .map_or(b.len(), |p| i + p);
                if name == "script" {
                    body = html.get(i..close).unwrap_or("").to_string();
                }
                i = close;
            }
            let name = if is_end { format!("/{name}") } else { name };
            elems.push(Elem { name, raw, body });
        }
        Doc { elems, lower }
    }
}

/// Index of the `>` that closes the tag starting at `start`. Quotes only open after `=`, so a
/// stray apostrophe in unquoted text does not swallow the rest of the page.
pub(super) fn tag_end(b: &[u8], start: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    let mut after_eq = false;
    for (off, &c) in b.iter().enumerate().skip(start + 1) {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None => match c {
                b'"' | b'\'' if after_eq => quote = Some(c),
                b'>' => return Some(off),
                _ => {}
            },
        }
        if !c.is_ascii_whitespace() {
            after_eq = c == b'=';
        }
    }
    None
}

/// Attributes of one tag: lowercase names, trimmed values. Boolean attributes get "".
pub(super) fn attrs(raw: &str) -> Attrs {
    let b = raw.as_bytes();
    let mut out = Vec::new();
    let mut i = 1usize;
    while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' && b[i] != b'/' {
        i += 1;
    }
    while i < b.len() && out.len() < 256 {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        if i >= b.len() || b[i] == b'>' {
            break;
        }
        let name_at = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'>' {
            i += 1;
        }
        let name = raw.get(name_at..i).unwrap_or("").to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let quote = b[i];
                i += 1;
                let value_at = i;
                while i < b.len() && b[i] != quote {
                    i += 1;
                }
                value = raw.get(value_at..i).unwrap_or("").to_string();
                if i < b.len() {
                    i += 1;
                }
            } else {
                let value_at = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                value = raw.get(value_at..i).unwrap_or("").to_string();
            }
        }
        if !name.is_empty() {
            out.push((name, value.trim().to_string()));
        }
    }
    out
}

pub(super) fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

/// A subresource reference from the markup.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Script,
    Style,
    Other,
}

pub(super) struct Resource {
    pub(super) tag: &'static str,
    pub(super) url: String,
    pub(super) kind: Kind,
    pub(super) integrity: bool,
    pub(super) nonce: bool,
}

pub(super) fn resources(doc: &Doc) -> Vec<Resource> {
    let mut out = Vec::new();
    for e in &doc.elems {
        let (tag, attr_name): (&'static str, &str) = match e.name.as_str() {
            "img" => ("img", "src"),
            "script" => ("script", "src"),
            "iframe" => ("iframe", "src"),
            "video" => ("video", "src"),
            "audio" => ("audio", "src"),
            "source" => ("source", "src"),
            "embed" => ("embed", "src"),
            "object" => ("object", "data"),
            "link" => ("link", "href"),
            _ => continue,
        };
        let a = attrs(&e.raw);
        let Some(url) = attr(&a, attr_name).filter(|v| !v.is_empty()) else {
            continue;
        };
        let kind = match tag {
            "script" => Kind::Script,
            "link" => {
                let rel = attr(&a, "rel").unwrap_or("").to_ascii_lowercase();
                let tokens: Vec<&str> = rel.split_ascii_whitespace().collect();
                if tokens.contains(&"stylesheet") {
                    Kind::Style
                } else if tokens.iter().any(|t| FETCH_RELS.contains(t)) {
                    Kind::Other
                } else {
                    continue;
                }
            }
            _ => Kind::Other,
        };
        out.push(Resource {
            tag,
            url: url.to_string(),
            kind,
            integrity: attr(&a, "integrity").is_some_and(|v| !v.is_empty()),
            nonce: attr(&a, "nonce").is_some_and(|v| !v.is_empty()),
        });
    }
    out
}

/// A `<form>` and what sits inside it.
pub(super) struct Form {
    pub(super) attrs: Attrs,
    /// Submit-capable controls (submit and image inputs, and buttons that are not plain).
    pub(super) controls: Vec<Attrs>,
    pub(super) password_inputs: usize,
    pub(super) email_inputs: usize,
    pub(super) textareas: usize,
    /// Lowercase markup inside the form, for captcha and honeypot markers.
    pub(super) inner: String,
}

impl Form {
    fn absorb(&mut self, e: &Elem) {
        self.inner.push_str(&e.raw.to_ascii_lowercase());
        match e.name.as_str() {
            "input" => {
                let a = attrs(&e.raw);
                let disabled = a.iter().any(|(k, _)| k == "disabled");
                match attr(&a, "type")
                    .unwrap_or("text")
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "password" if !disabled => self.password_inputs += 1,
                    "email" => self.email_inputs += 1,
                    "submit" | "image" => self.controls.push(a),
                    _ => {}
                }
            }
            "button" => {
                let a = attrs(&e.raw);
                let kind = attr(&a, "type").unwrap_or("submit").to_ascii_lowercase();
                if !matches!(kind.as_str(), "button" | "reset" | "menu") {
                    self.controls.push(a);
                }
            }
            "textarea" => self.textareas += 1,
            _ => {}
        }
    }
}

pub(super) fn forms(doc: &Doc) -> Vec<Form> {
    let mut out = Vec::new();
    let mut current: Option<Form> = None;
    for e in &doc.elems {
        match e.name.as_str() {
            "form" => {
                out.extend(current.take());
                current = Some(Form {
                    attrs: attrs(&e.raw),
                    controls: Vec::new(),
                    password_inputs: 0,
                    email_inputs: 0,
                    textareas: 0,
                    inner: String::new(),
                });
            }
            "/form" => out.extend(current.take()),
            _ => {
                if let Some(f) = current.as_mut() {
                    f.absorb(e);
                }
            }
        }
    }
    out.extend(current);
    out
}

// ---------------------------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------------------------

pub(super) fn scheme_of(url: &str) -> String {
    url.split_once("://")
        .map(|(s, _)| s.to_ascii_lowercase())
        .unwrap_or_default()
}

pub(super) fn strip_port(host: &str) -> &str {
    host.split(':').next().unwrap_or(host)
}

pub(super) fn is_local_host(host: &str) -> bool {
    let h = strip_port(host);
    h == "localhost"
        || h.ends_with(".localhost")
        || h.ends_with(".local")
        || h.starts_with("127.")
        || h.starts_with("10.")
        || h.starts_with("192.168.")
        || host.starts_with("[::1]")
}

pub(super) fn cross_origin(page_host: &str, abs: &str) -> bool {
    matches!(scheme_of(abs).as_str(), "http" | "https")
        && strip_port(&host_of(abs)) != strip_port(page_host)
}

pub(super) fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

/// Up to ten items, joined; the rest are counted.
pub(super) fn list(items: &[String]) -> String {
    let shown: Vec<&str> = items.iter().take(10).map(String::as_str).collect();
    let more = items.len().saturating_sub(shown.len());
    if more == 0 {
        shown.join(", ")
    } else {
        format!("{} and {more} more", shown.join(", "))
    }
}

pub(super) fn short(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

pub(super) fn is_upper_or_digit(c: u8) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit()
}

pub(super) fn is_alnum(c: u8) -> bool {
    c.is_ascii_alphanumeric()
}

pub(super) fn is_token_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
}

pub(super) fn window(text: &str, start: usize, len: usize) -> &str {
    let mut end = (start + len).min(text.len());
    while end > start && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(start..end).unwrap_or("")
}

pub(super) fn query_param(url: &str, key: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    query
        .split(['&', '#'])
        .find_map(|kv| kv.strip_prefix(key).and_then(|r| r.strip_prefix('=')))
        .map(|v| {
            v.chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect::<String>()
        })
        .filter(|v| !v.is_empty())
}

/// Whether the start page's own headers carry the named CSP directive.
pub(super) fn has_directive(policy: &str, name: &str) -> bool {
    csp_directives(policy).iter().any(|(n, _)| n == name)
}
