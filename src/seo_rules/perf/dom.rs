//! Minimal HTML tree for the perf rules: an element arena with parent links, implicit end tags for
//! the common cases, and raw-text elements (script, style, noscript and similar) whose content is
//! kept as text and never parsed. It approximates a browser parse closely enough to count nodes,
//! depth and children; it is not a conforming HTML parser.

/// Elements whose content is raw text. Their children are not parsed, so they are not counted.
const RAW_TEXT: &[&str] = &[
    "script", "style", "textarea", "title", "noscript", "template", "iframe", "xmp", "noembed",
    "noframes",
];

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "keygen", "link", "meta", "param",
    "source", "track", "wbr",
];

/// Opening one of these closes an open `<p>`.
const CLOSES_P: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "details",
    "div",
    "dl",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
];

/// Open elements kept on the stack. Deeper elements are still counted, but not pushed, so that
/// unbalanced input cannot make the walk unbounded.
const MAX_STACK: usize = 512;

/// One element of the document.
#[derive(Debug, Default)]
pub(super) struct El {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub parent: Option<usize>,
    /// Direct element children.
    pub children: usize,
    /// Levels from `<body>` (which is 1) down to this element; zero outside the body.
    pub depth: usize,
    pub in_body: bool,
    pub in_head: bool,
    /// Text of a script or style element; empty for everything else.
    pub raw: String,
}

impl El {
    /// The value of one attribute. Names are lowercase.
    pub(super) fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k.as_str() == name)
            .map(|(_, v)| v.as_str())
    }

    pub(super) fn has(&self, name: &str) -> bool {
        self.attr(name).is_some()
    }

    pub(super) fn classes(&self) -> std::str::SplitAsciiWhitespace<'_> {
        self.attr("class").unwrap_or("").split_ascii_whitespace()
    }

    /// The inline style with case and whitespace removed, for substring tests.
    pub(super) fn style(&self) -> String {
        self.attr("style")
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase()
    }
}

/// A parsed document.
#[derive(Debug, Default)]
pub(super) struct Doc {
    pub els: Vec<El>,
    /// Whether a `<body>` start tag was seen.
    pub has_body: bool,
    /// Non-whitespace characters of text inside the body, outside raw-text elements.
    pub text_chars: usize,
}

impl Doc {
    pub(super) fn parse(html: &str) -> Doc {
        let mut p = Parser {
            html,
            lower: html.to_ascii_lowercase(),
            doc: Doc::default(),
            stack: Vec::new(),
            body_pos: None,
            head_open: 0,
        };
        let mut pos = 0;
        while pos < html.len() {
            let Some(off) = html[pos..].find('<') else {
                p.text(&html[pos..]);
                break;
            };
            p.text(&html[pos..pos + off]);
            pos += off;
            let rest = &html[pos..];
            pos += if rest.starts_with("<!--") {
                rest.find("-->").map_or(rest.len(), |e| e + 3)
            } else if rest.starts_with("<!") || rest.starts_with("<?") {
                rest.find('>').map_or(rest.len(), |e| e + 1)
            } else if rest.starts_with("</") {
                let name = rest[2..][..name_len(&rest[2..])].to_ascii_lowercase();
                if !name.is_empty() {
                    p.close(&name);
                }
                rest.find('>').map_or(rest.len(), |e| e + 1)
            } else if rest.as_bytes().get(1).is_some_and(u8::is_ascii_alphabetic) {
                p.open(pos) - pos
            } else {
                1
            };
        }
        p.doc.has_body = p.doc.els.iter().any(|e| e.name == "body");
        p.doc
    }

    /// The element at `i` and up to `levels` of its ancestors, nearest first.
    pub(super) fn chain(&self, i: usize, levels: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut cur = Some(i);
        while let Some(c) = cur {
            if out.len() > levels {
                break;
            }
            out.push(c);
            cur = self.els[c].parent;
        }
        out
    }
}

struct Parser<'a> {
    html: &'a str,
    /// ASCII-lowercased copy, same byte offsets as `html`, for case-insensitive searches.
    lower: String,
    doc: Doc,
    /// Indices of open elements.
    stack: Vec<usize>,
    /// Position in `stack` of the open `<body>`.
    body_pos: Option<usize>,
    head_open: usize,
}

impl Parser<'_> {
    fn text(&mut self, s: &str) {
        if self.body_pos.is_some() {
            self.doc.text_chars += s.chars().filter(|c| !c.is_whitespace()).count();
        }
    }

    /// Parse the start tag at byte `lt`. Returns the absolute position after the tag, or after
    /// the raw-text element's end tag.
    fn open(&mut self, lt: usize) -> usize {
        let rest = &self.html[lt + 1..];
        let n = name_len(rest);
        let name = rest[..n].to_ascii_lowercase();
        let (attrs, used, self_close) = parse_attrs(&rest[n..]);
        let tag_end = lt + 1 + n + used;

        self.implicit_close(&name);
        let parent = self.stack.last().copied();
        if let Some(p) = parent {
            self.doc.els[p].children += 1;
        }
        let in_body = self.body_pos.is_some() || name == "body";
        let depth = if in_body {
            let base = self.body_pos.unwrap_or(self.stack.len());
            self.stack.len() - base + 1
        } else {
            0
        };
        let idx = self.doc.els.len();
        self.doc.els.push(El {
            name: name.clone(),
            attrs,
            parent,
            children: 0,
            depth,
            in_body,
            in_head: self.head_open > 0 || name == "head",
            raw: String::new(),
        });

        if RAW_TEXT.contains(&name.as_str()) {
            let close_at = self.lower[tag_end..]
                .find(&format!("</{name}"))
                .map_or(self.html.len(), |e| tag_end + e);
            if name == "script" || name == "style" {
                self.doc.els[idx].raw = self.html[tag_end..close_at].to_string();
            }
            return if close_at >= self.html.len() {
                self.html.len()
            } else {
                self.html[close_at..]
                    .find('>')
                    .map_or(self.html.len(), |e| close_at + e + 1)
            };
        }

        if !(VOID.contains(&name.as_str()) || self_close) && self.stack.len() < MAX_STACK {
            self.stack.push(idx);
            if name == "body" {
                self.body_pos = Some(self.stack.len() - 1);
            }
            if name == "head" {
                self.head_open += 1;
            }
        }
        tag_end
    }

    /// Close the nearest open element with this name, and everything opened inside it.
    fn close(&mut self, name: &str) {
        let found = self
            .stack
            .iter()
            .rposition(|&i| self.doc.els[i].name == name);
        if let Some(k) = found {
            self.pop_to(k);
        }
    }

    fn pop_to(&mut self, k: usize) {
        if self.body_pos.is_some_and(|b| b >= k) {
            self.body_pos = None;
        }
        for i in self.stack.drain(k..) {
            if self.doc.els[i].name == "head" {
                self.head_open = self.head_open.saturating_sub(1);
            }
        }
    }

    /// Pop open elements that the new start tag implicitly ends.
    fn implicit_close(&mut self, new: &str) {
        while let Some(&top) = self.stack.last() {
            let closes = match self.doc.els[top].name.as_str() {
                "p" => CLOSES_P.contains(&new),
                "li" => new == "li",
                "option" => matches!(new, "option" | "optgroup"),
                "dt" | "dd" => matches!(new, "dt" | "dd"),
                "td" | "th" => matches!(new, "td" | "th" | "tr"),
                "tr" => new == "tr",
                _ => false,
            };
            if !closes {
                break;
            }
            let k = self.stack.len() - 1;
            self.pop_to(k);
        }
    }
}

/// Length of a tag name at the start of `s`.
fn name_len(s: &str) -> usize {
    s.bytes()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b':')
        .count()
}

/// Attributes of a start tag, from just after the tag name through the closing `>`. Returns the
/// attributes, the bytes consumed, and whether the tag ended with `/>`.
fn parse_attrs(s: &str) -> (Vec<(String, String)>, usize, bool) {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut self_close = false;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'>' {
            return (out, i + 1, self_close);
        }
        if c == b'/' {
            self_close = true;
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len()
            && !matches!(
                b[i],
                b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' | b'=' | b'>' | b'/'
            )
        {
            i += 1;
        }
        let name = s[start..i].to_ascii_lowercase();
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
                let vs = i;
                while i < b.len() && b[i] != quote {
                    i += 1;
                }
                value = s[vs..i].to_string();
                if i < b.len() {
                    i += 1;
                }
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                value = s[vs..i].to_string();
            }
        }
        if !name.is_empty() {
            out.push((name, value));
        }
        self_close = false;
    }
    (out, b.len(), self_close)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nests_and_closes_implicitly() {
        let doc = Doc::parse("<html><body><div><p>a<p>b</div><span>c</span></body></html>");
        let names: Vec<&str> = doc.els.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["html", "body", "div", "p", "p", "span"]);
        let div = &doc.els[2];
        assert_eq!((div.depth, div.children), (2, 2));
        assert_eq!(doc.els[1].children, 2);
        assert!(doc.has_body);
        assert_eq!(doc.text_chars, 3);
    }

    #[test]
    fn raw_text_is_not_parsed() {
        let doc = Doc::parse(
            "<body><script>if (a<b) { x = '<div>'; }</script><img src=\"a.png\"></body>",
        );
        assert_eq!(doc.els.iter().filter(|e| e.name == "div").count(), 0);
        assert!(doc.els[1].raw.contains("<div>"));
        assert_eq!(doc.els[0].children, 2);
    }

    #[test]
    fn attributes_quoted_and_bare() {
        let doc = Doc::parse("<body><img SRC='a.png' loading=lazy alt=\"x y\" hidden /></body>");
        let img = &doc.els[1];
        assert_eq!(img.attr("src"), Some("a.png"));
        assert_eq!(img.attr("loading"), Some("lazy"));
        assert_eq!(img.attr("alt"), Some("x y"));
        assert!(img.has("hidden"));
    }

    #[test]
    fn head_and_body_flags() {
        let doc = Doc::parse("<html><head><script src=a.js></script></head><body><p>x</p></body>");
        assert!(doc.els[2].in_head);
        assert!(!doc.els[4].in_head);
        assert!(doc.els[4].in_body);
    }

    #[test]
    fn every_prefix_parses_without_panic() {
        let fixture = "<!doctype html><html><body><p>héllo — ünïcode <!-- c --> \
            <script>var s = \"<b>\";</script><style>a{}</style><a href='x'>é</a>\
            <img alt=\"ß\" src=x.png /><textarea>&amp;</textarea></body></html>";
        for i in 0..=fixture.len() {
            if fixture.is_char_boundary(i) {
                let _ = Doc::parse(&fixture[..i]);
            }
        }
    }
}

#[cfg(test)]
mod tmp_dump {
    #[test]
    fn tmp_dump() {
        if let Ok(p) = std::env::var("PERF_DUMP") {
            let html = std::fs::read_to_string(p).unwrap_or_default();
            let doc = super::Doc::parse(&html);
            let body: Vec<&super::El> = doc.els.iter().filter(|e| e.in_body).collect();
            let nodes = body.iter().filter(|e| e.name != "body").count();
            let depth = body.iter().map(|e| e.depth).max().unwrap_or(0);
            let wide = body.iter().map(|e| e.children).max().unwrap_or(0);
            let total = doc.els.len();
            println!("DUMP body_nodes={nodes} depth={depth} wide={wide} total={total} text={} has_body={}", doc.text_chars, doc.has_body);
        }
    }
}
