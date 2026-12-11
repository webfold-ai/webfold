//! A bounded tag scanner for the microdata fault checks and the RDFa Lite reader. The shared
//! JSON-LD and microdata reader in `crate::dataset::markup` does not report which `itemprop`
//! sits outside every item, nor which `itemref` targets exist, so those facts are read here.
//! Script, style and comment bodies produce no events, so their text is never read as markup.

use crate::dataset::markup::decode_entities;

/// Events past this count are not produced, which bounds the scan of a very large page.
const MAX_EVENTS: usize = 400_000;

const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// One event of the page's markup.
#[derive(Debug, Clone, PartialEq)]
pub enum Ev {
    /// A start tag. `void` is true for elements that take no end tag.
    Open {
        name: String,
        attrs: Vec<(String, String)>,
        void: bool,
    },
    Close(String),
    /// Decoded text between tags, never empty.
    Text(String),
}

/// The events of `html`, at most `MAX_EVENTS` of them.
pub fn events(html: &str) -> Vec<Ev> {
    let b = html.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut text_from = 0;
    while i < b.len() && out.len() < MAX_EVENTS {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &html[i..];
        if rest.starts_with("<!--") {
            flush_text(html, text_from, i, &mut out);
            i = rest.find("-->").map_or(b.len(), |p| i + p + 3);
            text_from = i;
            continue;
        }
        let next = b.get(i + 1).copied().unwrap_or(0);
        if next == b'!' || next == b'?' {
            flush_text(html, text_from, i, &mut out);
            i = rest.find('>').map_or(b.len(), |p| i + p + 1);
            text_from = i;
            continue;
        }
        let closing = next == b'/';
        let name_at = i + 1 + usize::from(closing);
        if !b.get(name_at).is_some_and(u8::is_ascii_alphabetic) {
            i += 1; // a literal '<' in text
            continue;
        }
        flush_text(html, text_from, i, &mut out);
        let mut j = name_at;
        while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'/' && b[j] != b'>' {
            j += 1;
        }
        let name = html[name_at..j].to_ascii_lowercase();
        let (attrs, end) = parse_attrs(html, j);
        i = end;
        text_from = i;
        if closing {
            out.push(Ev::Close(name));
        } else if name == "script" || name == "style" {
            // The body is raw text: skip to its end tag without reading it as markup.
            i = find_close(html, i, &name)
                .and_then(|c| html[c..].find('>').map(|p| c + p + 1))
                .unwrap_or(b.len());
            text_from = i;
        } else {
            let void = VOID.contains(&name.as_str());
            out.push(Ev::Open { name, attrs, void });
        }
    }
    flush_text(html, text_from, b.len(), &mut out);
    out
}

fn flush_text(html: &str, from: usize, to: usize, out: &mut Vec<Ev>) {
    if to > from && out.len() < MAX_EVENTS {
        let t = decode_entities(&html[from..to]);
        if !t.is_empty() {
            out.push(Ev::Text(t));
        }
    }
}

fn find_close(html: &str, from: usize, name: &str) -> Option<usize> {
    let b = html.as_bytes();
    let mut at = from;
    while let Some(p) = html[at..].find("</") {
        let s = at + p;
        let end = s + 2 + name.len();
        if end <= b.len() && b[s + 2..end].eq_ignore_ascii_case(name.as_bytes()) {
            return Some(s);
        }
        at = s + 2;
    }
    None
}

/// Attributes from `i` (just after the tag name), and the index after the closing `>`.
fn parse_attrs(html: &str, mut i: usize) -> (Vec<(String, String)>, usize) {
    let b = html.as_bytes();
    let mut attrs: Vec<(String, String)> = Vec::new();
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        if i >= b.len() {
            return (attrs, b.len());
        }
        if b[i] == b'>' {
            return (attrs, i + 1);
        }
        let ns = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        let key = html[ns..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut val = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let vs = i + 1;
                let ve = b[vs..]
                    .iter()
                    .position(|&c| c == q)
                    .map_or(b.len(), |p| vs + p);
                val = decode_entities(&html[vs..ve]);
                i = (ve + 1).min(b.len());
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                val = decode_entities(&html[vs..i]);
            }
        }
        // Keep the first occurrence of a repeated attribute, as browsers do.
        if !key.is_empty() && !attrs.iter().any(|(k, _)| *k == key) {
            attrs.push((key, val));
        }
    }
}

/// The value of an attribute, when present.
pub fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

/// The whitespace-separated tokens of an attribute.
pub fn tokens(attrs: &[(String, String)], name: &str) -> Vec<String> {
    attr(attrs, name)
        .map(|v| v.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

/// The value a microdata or RDFa property reads from its element: the attribute the element
/// type carries the value in, or else `None` (the caller then uses the element's text).
pub fn attr_value(name: &str, attrs: &[(String, String)]) -> Option<String> {
    let key = match name {
        "meta" => "content",
        "a" | "area" | "link" => "href",
        "img" | "audio" | "video" | "source" | "embed" | "iframe" | "track" => "src",
        "object" => "data",
        "data" | "meter" => "value",
        "time" => "datetime",
        _ => return None,
    };
    attr(attrs, key)
        .map(|v| v.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_script_bodies_and_comments() {
        let ev = events(
            r#"<!-- <p itemprop="x"> --><script>var s = "<p itemprop='y'>";</script><b>hi</b>"#,
        );
        let opens: Vec<&str> = ev
            .iter()
            .filter_map(|e| match e {
                Ev::Open { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(opens, vec!["b"]);
    }

    #[test]
    fn reads_quoting_and_case() {
        let ev =
            events("<DIV ITEMSCOPE itemtype=https://schema.org/Thing data-x='a &amp; b'>t</DIV>");
        let Ev::Open { name, attrs, .. } = &ev[0] else {
            panic!("expected an open tag");
        };
        assert_eq!(name, "div");
        assert_eq!(attr(attrs, "itemscope"), Some(""));
        assert_eq!(attr(attrs, "itemtype"), Some("https://schema.org/Thing"));
        assert_eq!(attr(attrs, "data-x"), Some("a & b"));
        assert_eq!(ev[1], Ev::Text("t".into()));
        assert_eq!(ev[2], Ev::Close("div".into()));
    }

    #[test]
    fn truncated_input_does_not_panic() {
        for html in ["<div itemprop", "<script>x", "<!--", "<", "é<é", "</"] {
            let _ = events(html);
        }
    }
}
