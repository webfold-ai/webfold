//! Bounded HTML reader for the content rules. It is not a conforming parser: it reads tags,
//! attributes and text, skips comments and declarations, keeps the bodies of script, style, title
//! and textarea as text, and never panics on malformed markup. Every split point is an ASCII byte,
//! so slices always fall on character boundaries.

/// Tokens read from one document; the rest of an oversized document is ignored.
const MAX_TOKENS: usize = 200_000;
/// Tokens scanned when looking for the end of one element.
const MAX_SCAN: usize = 2_000;

const RAW_TEXT: &[&str] = &["script", "style", "title", "textarea"];
const NON_PROSE: &[&str] = &[
    "script", "style", "noscript", "template", "head", "title", "pre", "code", "samp", "kbd",
    "svg", "textarea",
];
const BLOCK: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "br",
    "dd",
    "div",
    "dl",
    "dt",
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
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "section",
    "table",
    "td",
    "th",
    "tr",
    "ul",
];

/// One start or end tag. Names and attribute names are lowercased.
#[derive(Debug, Clone)]
pub struct Tag {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    /// Byte offset of the `<`.
    pub start: usize,
    pub self_closing: bool,
}

impl Tag {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn has_attr(&self, name: &str) -> bool {
        self.attrs.iter().any(|(k, _)| k == name)
    }

    /// The inline style attribute, lowercased with whitespace removed.
    pub fn style(&self) -> String {
        self.attr("style")
            .unwrap_or("")
            .to_ascii_lowercase()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect()
    }

    pub fn class(&self) -> String {
        self.attr("class").unwrap_or("").to_ascii_lowercase()
    }

    /// Whether the space-separated `rel` attribute contains `word`.
    pub fn rel_has(&self, word: &str) -> bool {
        self.attr("rel")
            .unwrap_or("")
            .split_ascii_whitespace()
            .any(|r| r.eq_ignore_ascii_case(word))
    }
}

#[derive(Debug, Clone)]
pub enum Token<'a> {
    Open(Tag),
    Close(Tag),
    Text(&'a str),
}

/// One heading element: its level, its text and whether the markup hides it.
#[derive(Debug, Clone)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    pub hidden: bool,
}

enum Markup {
    Ignored,
    Open(Tag),
    Close(Tag),
}

/// Whether a normalized inline style (see [`Tag::style`]) hides its element from readers.
pub fn hides_inline(style: &str) -> bool {
    style.contains("display:none")
        || style.contains("visibility:hidden")
        || style.contains("font-size:0")
        || style.contains("opacity:0")
        || style.contains("text-indent:-")
        || ((style.contains("position:absolute") || style.contains("position:fixed"))
            && (style.contains("left:-") || style.contains("top:-")))
}

/// Read every tag and text run in `html`, up to the token cap.
pub fn tokenize(html: &str) -> Vec<Token<'_>> {
    let bytes = html.as_bytes();
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut text_from = 0usize;
    let mut i = 0usize;
    while i < bytes.len() && out.len() < MAX_TOKENS {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let Some((markup, end)) = markup_at(html, &lower, i) else {
            i += 1;
            continue;
        };
        push_text(&mut out, html, text_from, i);
        text_from = end;
        match markup {
            Markup::Ignored => {}
            Markup::Close(tag) => out.push(Token::Close(tag)),
            Markup::Open(tag) => {
                let raw = RAW_TEXT.contains(&tag.name.as_str()) && !tag.self_closing;
                let name = tag.name.clone();
                out.push(Token::Open(tag));
                if raw {
                    let close_at = lower
                        .get(end..)
                        .and_then(|rest| rest.find(&format!("</{name}")))
                        .map_or(bytes.len(), |p| end + p);
                    push_text(&mut out, html, end, close_at);
                    text_from = close_at;
                    i = close_at;
                    continue;
                }
            }
        }
        i = end;
    }
    push_text(&mut out, html, text_from, bytes.len());
    out
}

fn push_text<'a>(out: &mut Vec<Token<'a>>, html: &'a str, from: usize, to: usize) {
    if from < to {
        if let Some(s) = html.get(from..to) {
            out.push(Token::Text(s));
        }
    }
}

/// The markup starting at the `<` at byte `i`, and the byte just past it. `None` when the `<`
/// does not start a tag (it stays text).
fn markup_at(html: &str, lower: &str, i: usize) -> Option<(Markup, usize)> {
    let b = html.as_bytes();
    let next = *b.get(i + 1)?;
    if next == b'!' || next == b'?' {
        let end = if lower.get(i..)?.starts_with("<!--") {
            lower
                .get(i + 4..)?
                .find("-->")
                .map_or(b.len(), |p| i + 4 + p + 3)
        } else {
            find_after(b, i, b'>')
        };
        return Some((Markup::Ignored, end));
    }
    let closing = next == b'/';
    let name_start = if closing { i + 2 } else { i + 1 };
    if !b.get(name_start)?.is_ascii_alphabetic() {
        return None;
    }
    let mut j = name_start;
    while j < b.len() && (b[j].is_ascii_alphanumeric() || matches!(b[j], b'-' | b':' | b'_')) {
        j += 1;
    }
    let name = lower.get(name_start..j)?.to_string();
    let mut attrs = Vec::new();
    loop {
        while j < b.len() && (b[j].is_ascii_whitespace() || b[j] == b'/') {
            j += 1;
        }
        if j >= b.len() {
            return None;
        }
        if b[j] == b'>' {
            j += 1;
            break;
        }
        let attr_start = j;
        while j < b.len() && !b[j].is_ascii_whitespace() && !matches!(b[j], b'=' | b'>' | b'/') {
            j += 1;
        }
        if j == attr_start {
            // A stray `=` or similar: step over it so the loop always makes progress.
            j += 1;
            continue;
        }
        let attr_name = lower.get(attr_start..j)?.to_string();
        let mut k = j;
        while k < b.len() && b[k].is_ascii_whitespace() {
            k += 1;
        }
        let mut value = String::new();
        if k < b.len() && b[k] == b'=' {
            k += 1;
            while k < b.len() && b[k].is_ascii_whitespace() {
                k += 1;
            }
            if k < b.len() && (b[k] == b'"' || b[k] == b'\'') {
                let quote = b[k];
                let value_start = k + 1;
                let value_end = find_byte(b, value_start, quote).unwrap_or(b.len());
                value = html.get(value_start..value_end)?.to_string();
                j = (value_end + 1).min(b.len());
            } else {
                let value_start = k;
                while k < b.len() && !b[k].is_ascii_whitespace() && b[k] != b'>' {
                    k += 1;
                }
                value = html.get(value_start..k)?.to_string();
                j = k;
            }
        }
        attrs.push((attr_name, decode_entities(&value)));
    }
    let end = j;
    let inner = html.get(i..end)?.trim_end_matches('>').trim_end();
    let tag = Tag {
        name,
        attrs,
        start: i,
        self_closing: inner.ends_with('/'),
    };
    let markup = if closing {
        Markup::Close(tag)
    } else {
        Markup::Open(tag)
    };
    Some((markup, end))
}

fn find_byte(b: &[u8], from: usize, byte: u8) -> Option<usize> {
    b.get(from..)?
        .iter()
        .position(|&c| c == byte)
        .map(|p| from + p)
}

/// Index just past the first `byte` at or after `from`, or the end of the input.
fn find_after(b: &[u8], from: usize, byte: u8) -> usize {
    find_byte(b, from, byte).map_or(b.len(), |p| p + 1)
}

/// Decode the character references that matter for prose and attribute values. A single pass,
/// so `&amp;nbsp;` yields the literal text `&nbsp;`.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        let after = &rest[p..];
        match entity_at(after) {
            Some((c, used)) => {
                out.push(c);
                rest = &after[used..];
            }
            None => {
                out.push('&');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The character a reference at the start of `s` stands for, and the bytes it spans.
fn entity_at(s: &str) -> Option<(char, usize)> {
    let head = s.get(..s.len().min(12))?;
    let semi = head.find(';')?;
    let body = &s[1..semi];
    let c = match body {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '\u{a9}',
        "reg" => '\u{ae}',
        "trade" => '\u{2122}',
        "middot" => '\u{b7}',
        "ndash" => '\u{2013}',
        "mdash" => '\u{2014}',
        "hellip" => '\u{2026}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        _ => {
            let code = if let Some(hex) = body.strip_prefix("#x").or(body.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                body.strip_prefix('#')?.parse::<u32>().ok()?
            };
            char::from_u32(code)?
        }
    };
    Some((c, semi + 1))
}

/// Collapse runs of whitespace to single spaces and trim the ends.
pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A parsed document: its tokens, with helpers for the element views the rules need.
pub struct Doc<'a> {
    pub tokens: Vec<Token<'a>>,
}

impl<'a> Doc<'a> {
    pub fn parse(html: &'a str) -> Self {
        Doc {
            tokens: tokenize(html),
        }
    }

    /// Prose chunks: decoded text outside non-prose elements. Block-level boundaries appear as
    /// empty chunks so words on either side do not run together.
    pub fn prose_chunks(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut skip = 0usize;
        for t in &self.tokens {
            match t {
                Token::Open(tag) if NON_PROSE.contains(&tag.name.as_str()) && !tag.self_closing => {
                    skip += 1
                }
                Token::Close(tag) if NON_PROSE.contains(&tag.name.as_str()) => {
                    skip = skip.saturating_sub(1)
                }
                Token::Open(tag) | Token::Close(tag) => {
                    if BLOCK.contains(&tag.name.as_str()) {
                        out.push(String::new());
                    }
                }
                Token::Text(s) => {
                    if skip == 0 {
                        out.push(decode_entities(s));
                    }
                }
            }
        }
        out
    }

    /// Visible prose split at block boundaries (paragraphs, list items, table cells): one line of
    /// single-spaced words per block. Two adjacent blocks never join into one run of words.
    pub fn visible_blocks(&self) -> Vec<String> {
        let mut blocks = vec![String::new()];
        for chunk in self.prose_chunks() {
            if chunk.is_empty() {
                blocks.push(String::new());
            } else if let Some(last) = blocks.last_mut() {
                last.push(' ');
                last.push_str(&chunk);
            }
        }
        blocks
            .iter()
            .map(|b| collapse(b))
            .filter(|b| !b.is_empty())
            .collect()
    }

    /// Visible prose as one line of single-spaced words.
    pub fn visible(&self) -> String {
        let chunks = self.prose_chunks();
        collapse(&chunks.join(" "))
    }

    /// Every element of this name that is opened, as (token index, tag).
    pub fn opens(&self, name: &str) -> Vec<(usize, &Tag)> {
        self.tokens
            .iter()
            .enumerate()
            .filter_map(|(idx, t)| match t {
                Token::Open(tag) if tag.name == name => Some((idx, tag)),
                _ => None,
            })
            .collect()
    }

    /// Every start tag in document order, as (token index, tag).
    pub fn opens_all(&self) -> Vec<(usize, &Tag)> {
        self.tokens
            .iter()
            .enumerate()
            .filter_map(|(idx, t)| match t {
                Token::Open(tag) => Some((idx, tag)),
                _ => None,
            })
            .collect()
    }

    pub fn count_opens(&self, name: &str) -> usize {
        self.opens(name).len()
    }

    /// Token index of the first `</head>` or `<body>`, whichever comes first. Anything after it
    /// is outside the head.
    pub fn head_end(&self) -> Option<usize> {
        self.tokens.iter().enumerate().find_map(|(idx, t)| match t {
            Token::Close(tag) if tag.name == "head" => Some(idx),
            Token::Open(tag) if tag.name == "body" => Some(idx),
            _ => None,
        })
    }

    /// Whether the token at `idx` comes after the head ended.
    pub fn outside_head(&self, idx: usize) -> bool {
        self.head_end().is_some_and(|end| idx > end)
    }

    /// Text of every `<title>` element, as (token index, decoded text).
    pub fn titles(&self) -> Vec<(usize, String)> {
        self.opens("title")
            .into_iter()
            .map(|(idx, _)| {
                let text = match self.tokens.get(idx + 1) {
                    Some(Token::Text(s)) => collapse(&decode_entities(s)),
                    _ => String::new(),
                };
                (idx, text)
            })
            .collect()
    }

    /// Tokens strictly inside the element opened at `idx`, up to its matching close. Stops at the
    /// scan cap or the end of the document when the element never closes.
    pub fn inner(&self, idx: usize) -> &[Token<'a>] {
        let Some(Token::Open(open)) = self.tokens.get(idx) else {
            return &[];
        };
        let mut depth = 1usize;
        let limit = (idx + 1 + MAX_SCAN).min(self.tokens.len());
        for k in idx + 1..limit {
            match &self.tokens[k] {
                Token::Open(tag) if tag.name == open.name && !tag.self_closing => depth += 1,
                Token::Close(tag) if tag.name == open.name => {
                    depth -= 1;
                    if depth == 0 {
                        return &self.tokens[idx + 1..k];
                    }
                }
                _ => {}
            }
        }
        &self.tokens[idx + 1..limit]
    }

    /// Decoded text inside the element opened at `idx`.
    pub fn text_inside(&self, idx: usize) -> String {
        let mut text = String::new();
        for t in self.inner(idx) {
            match t {
                Token::Text(s) => {
                    text.push_str(&decode_entities(s));
                    text.push(' ');
                }
                Token::Open(tag) | Token::Close(tag) => {
                    if BLOCK.contains(&tag.name.as_str()) {
                        text.push(' ');
                    }
                }
            }
        }
        collapse(&text)
    }

    /// Headings in document order, with their text and whether the markup hides them.
    pub fn headings(&self) -> Vec<Heading> {
        let mut out = Vec::new();
        for (idx, tag) in self.tokens.iter().enumerate().filter_map(|(i, t)| match t {
            Token::Open(tag) => Some((i, tag)),
            _ => None,
        }) {
            let level = match tag.name.as_str() {
                "h1" => 1,
                "h2" => 2,
                "h3" => 3,
                "h4" => 4,
                "h5" => 5,
                "h6" => 6,
                _ => continue,
            };
            let style = tag.style();
            let hidden = tag.has_attr("hidden")
                || tag.attr("aria-hidden") == Some("true")
                || style.contains("display:none")
                || style.contains("visibility:hidden");
            out.push(Heading {
                level,
                text: self.text_inside(idx),
                hidden,
            });
        }
        out
    }

    /// Formatting elements closed out of order (`<b><i></b></i>`): one entry per close tag that
    /// names an open formatting element which is not the innermost open one.
    pub fn misnested_formatting(&self) -> Vec<String> {
        const FORMATTING: &[&str] = &[
            "a", "b", "i", "em", "strong", "u", "s", "small", "span", "sub", "sup", "code", "mark",
        ];
        let mut stack: Vec<&str> = Vec::new();
        let mut out = Vec::new();
        for t in &self.tokens {
            match t {
                Token::Open(tag)
                    if !tag.self_closing && FORMATTING.contains(&tag.name.as_str()) =>
                {
                    stack.push(tag.name.as_str());
                }
                Token::Close(tag) if FORMATTING.contains(&tag.name.as_str()) => {
                    if let Some(pos) = stack.iter().rposition(|n| *n == tag.name) {
                        if pos + 1 < stack.len() {
                            out.push(format!(
                                "</{}> closes while <{}> is still open",
                                tag.name,
                                stack[pos + 1]
                            ));
                        }
                        stack.truncate(pos);
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Opening tags of `name` nested in `outer`, counted once per inner occurrence.
    pub fn nested_pairs(&self, outer: &str, inner: &str) -> usize {
        let mut depth = 0usize;
        let mut count = 0usize;
        for t in &self.tokens {
            match t {
                // Check the inner match before opening the outer one, so `a` inside `a` counts.
                Token::Open(tag) if !tag.self_closing => {
                    if tag.name == inner && depth > 0 {
                        count += 1;
                    }
                    if tag.name == outer {
                        depth += 1;
                    }
                }
                Token::Close(tag) if tag.name == outer => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(html: &str) -> Vec<String> {
        tokenize(html)
            .iter()
            .map(|t| match t {
                Token::Open(tag) => format!("<{}", tag.name),
                Token::Close(tag) => format!("</{}", tag.name),
                Token::Text(s) => format!("'{s}'"),
            })
            .collect()
    }

    #[test]
    fn reads_tags_text_and_skips_comments() {
        let got = names("<!doctype html><!-- <p> --><p class=x>Hi</p>");
        assert_eq!(got, vec!["<p", "'Hi'", "</p"]);
    }

    #[test]
    fn script_body_is_one_text_token() {
        let got = names("<script>if (a < b) { x(\"</div>\") }</script>after");
        assert_eq!(got[0], "<script");
        assert!(got[1].starts_with("'if (a < b)"));
        assert_eq!(got[2], "</script");
        assert_eq!(got[3], "'after'");
    }

    #[test]
    fn malformed_markup_never_panics() {
        for html in [
            "<",
            "<a href=\"x",
            "<div =>",
            "</",
            "<!--",
            "a < b > c",
            "<p\u{e9}>x",
        ] {
            let _ = tokenize(html);
        }
        assert_eq!(names("a < b"), vec!["'a < b'"]);
    }

    #[test]
    fn decodes_entities_once() {
        assert_eq!(decode_entities("&amp;nbsp;"), "&nbsp;");
        assert_eq!(decode_entities("a&nbsp;b &#65;&#x42;"), "a\u{a0}b AB");
        assert_eq!(decode_entities("fish & chips"), "fish & chips");
    }

    #[test]
    fn visible_skips_scripts_and_code() {
        let doc = Doc::parse("<p>Hello <code>x()</code><script>y()</script>world</p>");
        assert_eq!(doc.visible(), "Hello world");
    }

    #[test]
    fn headings_report_hidden_state() {
        let doc = Doc::parse("<h1>Top</h1><h2 hidden>Gone</h2><h3></h3>");
        let hs = doc.headings();
        assert_eq!(hs.len(), 3);
        assert_eq!(hs[0].text, "Top");
        assert!(!hs[0].hidden);
        assert!(hs[1].hidden);
        assert!(hs[2].text.is_empty());
    }

    #[test]
    fn nested_pairs_counts_inner_inside_outer() {
        let doc = Doc::parse("<a href=x><button>b</button></a><a><span></span></a>");
        assert_eq!(doc.nested_pairs("a", "button"), 1);
        assert_eq!(doc.nested_pairs("a", "span"), 1);
        assert_eq!(doc.nested_pairs("button", "a"), 0);
    }

    #[test]
    fn hides_inline_recognises_common_techniques() {
        assert!(hides_inline("display:none"));
        assert!(hides_inline("position:absolute;left:-9999px"));
        assert!(!hides_inline("position:absolute;top:0"));
    }
}
