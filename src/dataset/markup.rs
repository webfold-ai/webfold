//! A small, forgiving HTML scanner for the three things the dataset harvester needs from a page:
//! `application/ld+json` script bodies, schema.org microdata items, and `<a href>` links.
//!
//! It is not an HTML5 parser. It never panics on malformed input: an unterminated tag or script
//! ends the scan, an end tag with no open element is ignored. The tokenizer only slices at ASCII
//! delimiters, so every slice is on a character boundary.

use serde_json::{Map, Value};

/// A script body is ignored beyond this size (a JSON-LD dataset description is a few KB; a
/// multi-MB block is a data dump, not markup).
pub const MAX_JSONLD_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug)]
enum Tok {
    Start(String, Vec<(String, String)>),
    End(String),
    Text(String),
    /// `<script>` with its raw (undecoded) body.
    Script(Vec<(String, String)>, String),
}

const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

fn tokenize(html: &str) -> Vec<Tok> {
    let b = html.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0;
    let mut text_from = 0;
    macro_rules! flush {
        ($end:expr) => {
            if $end > text_from {
                toks.push(Tok::Text(decode_entities(&html[text_from..$end])));
            }
        };
    }
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &html[i..];
        if rest.starts_with("<!--") {
            flush!(i);
            i = rest.find("-->").map_or(b.len(), |p| i + p + 3);
            text_from = i;
            continue;
        }
        let next = b.get(i + 1).copied().unwrap_or(0);
        if next == b'!' || next == b'?' {
            flush!(i);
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
        flush!(i);
        let mut j = name_at;
        while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'/' && b[j] != b'>' {
            j += 1;
        }
        let name = html[name_at..j].to_ascii_lowercase();
        let (attrs, end) = parse_attrs(html, j);
        i = end;
        text_from = i;
        if closing {
            toks.push(Tok::End(name));
        } else if name == "script" || name == "style" {
            let body_end = find_close(html, i, &name).unwrap_or(b.len());
            if name == "script" {
                toks.push(Tok::Script(attrs, html[i..body_end].to_string()));
            }
            i = html[body_end..]
                .find('>')
                .map_or(b.len(), |p| body_end + p + 1);
            text_from = i;
        } else {
            toks.push(Tok::Start(name, attrs));
        }
    }
    flush!(b.len());
    toks
}

/// Index of the next `</name` (ASCII case-insensitive) at or after `from`.
fn find_close(html: &str, from: usize, name: &str) -> Option<usize> {
    let b = html.as_bytes();
    let mut at = from;
    while let Some(p) = html[at..].find('<') {
        let s = at + p;
        let end = s + 2 + name.len();
        if b.get(s + 1) == Some(&b'/')
            && end <= b.len()
            && b[s + 2..end].eq_ignore_ascii_case(name.as_bytes())
        {
            return Some(s);
        }
        at = s + 1;
    }
    None
}

/// Parse attributes starting at `i` (just after the tag name); returns them and the index after `>`.
fn parse_attrs(html: &str, mut i: usize) -> (Vec<(String, String)>, usize) {
    let b = html.as_bytes();
    let mut attrs = Vec::new();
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
        if !key.is_empty() {
            attrs.push((key, val));
        }
    }
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

/// First matching real start tag's attribute. The predicate and returned value
/// must be on the same token; comments and script/style bodies are not tags.
pub fn matching_tag_attr(
    html: &str,
    tag: &str,
    key: &str,
    value: &str,
    requested: &str,
) -> Option<String> {
    tokenize(html).into_iter().find_map(|tok| match tok {
        Tok::Start(t, attrs)
            if t == tag
                && attr(&attrs, key).is_some_and(|v| v.trim().eq_ignore_ascii_case(value)) =>
        {
            attr(&attrs, requested).map(str::to_owned)
        }
        _ => None,
    })
}

/// Every `<meta>` tag's key and `content`, in page order: the key is the `property` attribute (OpenGraph,
/// `product:price:amount`, ...) or else `name` (`description`, `twitter:*`), lowercased; tags without a key or a
/// content are skipped. Attribute order and quoting do not matter (it uses the same tokenizer as JSON-LD and
/// microdata), unlike a substring search.
pub fn meta_tags(html: &str) -> Vec<(String, String)> {
    tokenize(html)
        .into_iter()
        .filter_map(|t| match t {
            Tok::Start(name, attrs) if name == "meta" => {
                let key = attr(&attrs, "property")
                    .or_else(|| attr(&attrs, "name"))?
                    .trim()
                    .to_ascii_lowercase();
                let content = attr(&attrs, "content")?.trim().to_string();
                if key.is_empty() || content.is_empty() {
                    return None;
                }
                Some((key, content))
            }
            _ => None,
        })
        .collect()
}

/// The `<title>` text, whitespace collapsed (`None` when there is none or it is empty).
pub fn title_text(html: &str) -> Option<String> {
    let mut inside = false;
    let mut out = String::new();
    for t in tokenize(html) {
        match t {
            Tok::Start(name, _) if name == "title" => inside = true,
            Tok::End(name) if name == "title" => break,
            Tok::Text(text) if inside => out.push_str(&text),
            _ => {}
        }
    }
    let t = collapse_ws(&out);
    (!t.is_empty()).then_some(t)
}

/// Decode the entities that occur in real attribute and text values.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let decoded = rest.find(';').filter(|&e| e <= 10).and_then(|e| {
            let ent = &rest[1..e];
            let ch = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => ent.strip_prefix('#').and_then(|n| {
                    let code = match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok(),
                        None => n.parse().ok(),
                    };
                    code.and_then(char::from_u32)
                }),
            };
            ch.map(|c| (c, e + 1))
        });
        match decoded {
            Some((c, used)) => {
                out.push(c);
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The raw bodies of every `<script type="application/ld+json">` in `html`, comment and CDATA
/// wrappers removed. Oversized bodies are returned as `Err` so the caller can report them.
pub fn jsonld_blocks(html: &str) -> Vec<Result<String, String>> {
    tokenize(html)
        .into_iter()
        .filter_map(|t| match t {
            Tok::Script(attrs, body) => {
                let ty = attr(&attrs, "type")?;
                let ty = ty.split(';').next().unwrap_or("").trim();
                if !ty.eq_ignore_ascii_case("application/ld+json") {
                    return None;
                }
                if body.len() > MAX_JSONLD_BYTES {
                    return Some(Err(format!(
                        "JSON-LD block of {} bytes skipped",
                        body.len()
                    )));
                }
                Some(Ok(strip_wrappers(&body)))
            }
            _ => None,
        })
        .collect()
}

fn strip_wrappers(body: &str) -> String {
    let mut s = body.trim().trim_start_matches('\u{feff}').trim();
    for (open, close) in [
        ("<!--", "-->"),
        ("//<![CDATA[", "//]]>"),
        ("<![CDATA[", "]]>"),
    ] {
        if let Some(inner) = s.strip_prefix(open) {
            s = inner.trim();
            if let Some(inner) = s.strip_suffix(close) {
                s = inner.trim();
            }
        }
    }
    s.to_string()
}

/// Every `href` of an `<a>` element, as written (the caller resolves it against the page URL).
pub fn links(html: &str) -> Vec<String> {
    tokenize(html)
        .into_iter()
        .filter_map(|t| match t {
            Tok::Start(name, attrs) if name == "a" => attr(&attrs, "href").map(str::to_string),
            _ => None,
        })
        .collect()
}

// ── microdata ────────────────────────────────────────────────────────────────

enum PropKind {
    Text(String),
    Nested,
}

struct Prop {
    names: Vec<String>,
    owner: usize,
    kind: PropKind,
}

struct Frame {
    tag: String,
    item: Option<usize>,
    prop: Option<Prop>,
}

struct Builder {
    items: Vec<Map<String, Value>>,
    top: Vec<Value>,
    stack: Vec<Frame>,
}

impl Builder {
    fn add(&mut self, owner: usize, name: &str, v: Value) {
        let m = &mut self.items[owner];
        match m.get_mut(name) {
            None => {
                m.insert(name.to_string(), v);
            }
            Some(Value::Array(a)) => a.push(v),
            Some(old) => {
                let first = old.take();
                *old = Value::Array(vec![first, v]);
            }
        }
    }

    fn owner(&self) -> Option<usize> {
        self.stack.iter().rev().find_map(|f| f.item)
    }

    fn pop(&mut self) {
        let Some(f) = self.stack.pop() else { return };
        let mut done = None;
        if let Some(idx) = f.item {
            done = Some(Value::Object(std::mem::take(&mut self.items[idx])));
        }
        match f.prop {
            Some(Prop {
                names,
                owner,
                kind: PropKind::Text(t),
            }) => {
                let t = collapse_ws(&t);
                if !t.is_empty() {
                    for n in &names {
                        self.add(owner, n, Value::String(t.clone()));
                    }
                }
            }
            Some(Prop {
                names,
                owner,
                kind: PropKind::Nested,
            }) => {
                if let Some(v) = done {
                    for n in &names {
                        self.add(owner, n, v.clone());
                    }
                }
            }
            None => {
                if let Some(v) = done {
                    self.top.push(v);
                }
            }
        }
    }
}

/// The top-level microdata items of a page (`itemscope` elements that are not the value of an
/// `itemprop`), as JSON-LD-shaped objects: `@type` holds the `itemtype` URL, `@id` the `itemid`,
/// and a property that occurs once is a scalar, more than once an array.
pub fn microdata_items(html: &str) -> Vec<Value> {
    let mut b = Builder {
        items: Vec::new(),
        top: Vec::new(),
        stack: Vec::new(),
    };
    for t in tokenize(html) {
        match t {
            Tok::Text(text) => {
                for f in &mut b.stack {
                    if let Some(Prop {
                        kind: PropKind::Text(buf),
                        ..
                    }) = &mut f.prop
                    {
                        buf.push_str(&text);
                    }
                }
            }
            Tok::End(name) => {
                if let Some(pos) = b.stack.iter().rposition(|f| f.tag == name) {
                    while b.stack.len() > pos {
                        b.pop();
                    }
                }
            }
            Tok::Script(..) => {}
            Tok::Start(name, attrs) => start(&mut b, name, &attrs),
        }
    }
    while !b.stack.is_empty() {
        b.pop();
    }
    b.top
}

fn start(b: &mut Builder, name: String, attrs: &[(String, String)]) {
    let void = VOID.contains(&name.as_str());
    let props: Vec<String> = attr(attrs, "itemprop")
        .map(|p| p.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default();
    let owner = b.owner();
    let mut frame = Frame {
        tag: name.clone(),
        item: None,
        prop: None,
    };
    if attrs.iter().any(|(k, _)| k == "itemscope") {
        let mut m = Map::new();
        if let Some(ty) = attr(attrs, "itemtype").and_then(|t| t.split_whitespace().next()) {
            m.insert("@type".into(), Value::String(ty.to_string()));
        }
        if let Some(id) = attr(attrs, "itemid").filter(|s| !s.is_empty()) {
            m.insert("@id".into(), Value::String(id.to_string()));
        }
        b.items.push(m);
        frame.item = Some(b.items.len() - 1);
        if let (false, Some(owner)) = (props.is_empty(), owner) {
            frame.prop = Some(Prop {
                names: props,
                owner,
                kind: PropKind::Nested,
            });
        }
    } else if let (false, Some(owner)) = (props.is_empty(), owner) {
        let by_attr = match name.as_str() {
            "meta" => attr(attrs, "content"),
            "a" | "area" | "link" => attr(attrs, "href"),
            "img" | "audio" | "video" | "source" | "embed" | "iframe" | "track" => {
                attr(attrs, "src")
            }
            "object" => attr(attrs, "data"),
            "data" | "meter" => attr(attrs, "value"),
            "time" => attr(attrs, "datetime"),
            _ => None,
        };
        match by_attr {
            Some(v) => {
                let v = collapse_ws(v);
                if !v.is_empty() {
                    for n in &props {
                        b.add(owner, n, Value::String(v.clone()));
                    }
                }
            }
            None if !void => {
                frame.prop = Some(Prop {
                    names: props,
                    owner,
                    kind: PropKind::Text(String::new()),
                });
            }
            None => {}
        }
    }
    if !void {
        b.stack.push(frame);
    } else if frame.item.is_some() {
        // `<link itemscope ...>`: an item with no children.
        b.stack.push(frame);
        b.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_jsonld_blocks_with_odd_attributes_and_wrappers() {
        let html = r#"<SCRIPT TYPE='application/ld+json; charset=utf-8'>
            <!-- {"@type":"Dataset","name":"a"} -->
            </SCRIPT><script type="text/javascript">var x = "<b>";</script>
            <script id=x type=application/ld+json>//<![CDATA[
            {"@type":"Dataset","name":"b"}
            //]]></script>"#;
        let blocks = jsonld_blocks(html);
        assert_eq!(blocks.len(), 2);
        assert_eq!(
            blocks[0].as_ref().unwrap(),
            r#"{"@type":"Dataset","name":"a"}"#
        );
        assert!(blocks[1].as_ref().unwrap().contains("\"b\""));
    }

    #[test]
    fn truncated_html_does_not_panic() {
        for html in [
            "<script type=\"application/ld+json\">{\"a\"",
            "<a href=\"x",
            "<div itemscope",
            "<",
            "<!--",
            "é<é",
        ] {
            let _ = jsonld_blocks(html);
            let _ = microdata_items(html);
            let _ = links(html);
        }
    }

    #[test]
    fn microdata_builds_nested_items() {
        let html = r#"<div itemscope itemtype="https://schema.org/Dataset">
            <h1 itemprop="name">Air &amp; Water</h1>
            <meta itemprop="keywords" content="air"><meta itemprop="keywords" content="water">
            <a itemprop="license" href="https://creativecommons.org/licenses/by/4.0/">CC</a>
            <div itemprop="distribution" itemscope itemtype="https://schema.org/DataDownload">
              <meta itemprop="encodingFormat" content="text/csv">
              <link itemprop="contentUrl" href="https://example.org/a.csv">
            </div>
            <span itemprop="creator" itemscope itemtype="https://schema.org/Organization"><span itemprop="name">Lab</span></span>
        </div><p itemprop="name">stray</p>"#;
        let items = microdata_items(html);
        assert_eq!(items.len(), 1);
        let d = &items[0];
        assert_eq!(d["@type"], "https://schema.org/Dataset");
        assert_eq!(d["name"], "Air & Water");
        assert_eq!(d["keywords"], json!(["air", "water"]));
        assert_eq!(d["license"], "https://creativecommons.org/licenses/by/4.0/");
        assert_eq!(d["distribution"]["encodingFormat"], "text/csv");
        assert_eq!(d["distribution"]["contentUrl"], "https://example.org/a.csv");
        assert_eq!(d["creator"]["name"], "Lab");
    }

    #[test]
    fn extracts_links() {
        assert_eq!(
            links(r#"<a href="/x">1</a><a name=y>2</a><a href=/z>3</a>"#),
            vec!["/x", "/z"]
        );
    }
}
