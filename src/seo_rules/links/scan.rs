//! Bounded scanner for raw HTML, shared by the links, images, mobile, URL and i18n rules.
//!
//! It reads element names and attributes as served: attribute values keep their whitespace,
//! comments are skipped, and `<script>`, `<style>` and `<noscript>` bodies are not read as markup.
//! Every scan is linear in the size of the document, and malformed markup never panics: it yields
//! fewer or looser elements instead.

/// Element cap per document. Anything past it is not judged.
const MAX_ELEMENTS: usize = 50_000;
/// Open-element depth cap. Deeper elements are read as empty, which keeps every stack walk short.
const MAX_DEPTH: usize = 256;

const VOID: [&str; 15] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "keygen", "param",
    "source", "track", "wbr",
];

/// One element of a document, with the byte offsets of its markup.
#[derive(Debug, Clone)]
pub struct El {
    /// Lowercase tag name.
    pub name: String,
    /// Attributes in document order; names lowercase, values untrimmed.
    pub attrs: Vec<(String, String)>,
    /// Offset of the opening `<`.
    pub open: usize,
    /// Offset just past the opening tag's `>`.
    pub body: usize,
    /// Offset of the closing tag's `<`, or the end of the document when it is never closed.
    pub close: usize,
    /// Offset just past the closing tag.
    pub end: usize,
    /// Inside a `nav`, `header`, `footer` or `aside` landmark.
    pub chrome: bool,
}

impl El {
    /// The value of an attribute, untrimmed. The first occurrence wins.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn has(&self, name: &str) -> bool {
        self.attr(name).is_some()
    }

    /// The markup between the opening and closing tags.
    pub fn inner<'a>(&self, html: &'a str) -> &'a str {
        html.get(self.body..self.close).unwrap_or("")
    }

    /// The whole element, from its opening tag to its closing tag.
    pub fn outer<'a>(&self, html: &'a str) -> &'a str {
        html.get(self.open..self.end).unwrap_or("")
    }
}

/// Every element of a document, in document order.
pub fn elements(html: &str) -> Vec<El> {
    let lower = html.to_ascii_lowercase();
    let len = html.len();
    let mut out: Vec<El> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut noscript = 0usize;
    let mut i = 0usize;
    while i < len && out.len() < MAX_ELEMENTS {
        let Some(rel) = lower.get(i..).and_then(|s| s.find('<')) else {
            break;
        };
        let lt = i + rel;
        let rest = &lower[lt..];
        if rest.starts_with("<!--") {
            i = rest.find("-->").map_or(len, |p| lt + p + 3);
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            let Some(gt) = rest.find('>') else { break };
            i = lt + gt + 1;
        } else if let Some(after) = rest.strip_prefix("</") {
            let Some(gt) = rest.find('>').map(|p| lt + p) else {
                break;
            };
            let name: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':')
                .collect();
            if name == "noscript" {
                noscript = noscript.saturating_sub(1);
            } else if let Some(pos) = stack.iter().rposition(|&j| out[j].name == name) {
                let matched = stack[pos];
                close_from(&mut out, &mut stack, pos, lt);
                out[matched].end = gt + 1;
            }
            i = gt + 1;
        } else if rest
            .as_bytes()
            .get(1)
            .is_some_and(|b| b.is_ascii_alphabetic())
        {
            let name_len = rest[1..]
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b':')
                .count();
            let name = lower[lt + 1..lt + 1 + name_len].to_string();
            let attrs_from = lt + 1 + name_len;
            let Some(gt) = tag_end(html, attrs_from) else {
                break;
            };
            let attrs_src = html.get(attrs_from..gt).unwrap_or("");
            let self_closing = attrs_src.trim_end().ends_with('/');
            let body = gt + 1;
            i = body;
            match name.as_str() {
                "script" | "style" => {
                    let close_pat = format!("</{name}");
                    i = lower[body..]
                        .find(&close_pat)
                        .and_then(|p| lower[body + p..].find('>').map(|q| body + p + q + 1))
                        .unwrap_or(len);
                    continue;
                }
                "noscript" => {
                    if !self_closing {
                        noscript += 1;
                    }
                    continue;
                }
                _ => {}
            }
            if noscript > 0 {
                continue;
            }
            // An anchor cannot hold another: a new one closes the open one and whatever it holds.
            if name == "a" {
                if let Some(pos) = stack.iter().rposition(|&j| out[j].name == "a") {
                    close_from(&mut out, &mut stack, pos, lt);
                }
            }
            let chrome = stack
                .iter()
                .any(|&j| matches!(out[j].name.as_str(), "nav" | "header" | "footer" | "aside"));
            let void = self_closing || VOID.contains(&name.as_str()) || stack.len() >= MAX_DEPTH;
            let (close, end) = if void { (body, body) } else { (len, len) };
            if !void {
                stack.push(out.len());
            }
            out.push(El {
                name,
                attrs: parse_attrs(attrs_src),
                open: lt,
                body,
                close,
                end,
                chrome,
            });
        } else {
            i = lt + 1;
        }
    }
    out
}

/// Close the open element at `stack[pos]` and everything opened after it, at offset `at`.
fn close_from(out: &mut [El], stack: &mut Vec<usize>, pos: usize, at: usize) {
    for &j in &stack[pos..] {
        out[j].close = at;
        out[j].end = at;
    }
    stack.truncate(pos);
}

/// The offset of the `>` that ends a tag, skipping quoted attribute values.
fn tag_end(html: &str, from: usize) -> Option<usize> {
    let bytes = html.as_bytes();
    let mut quote: Option<u8> = None;
    let mut prev = 0u8;
    for (k, &c) in bytes.iter().enumerate().skip(from) {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None => match c {
                b'"' | b'\'' if prev == b'=' => quote = Some(c),
                b'>' => return Some(k),
                _ => {}
            },
        }
        prev = c;
    }
    None
}

/// Attributes of one tag's text (everything between the tag name and the `>`).
fn parse_attrs(src: &str) -> Vec<(String, String)> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
            i += 1;
        }
        if i == start {
            i += 1;
            continue;
        }
        let name = String::from_utf8_lossy(&b[start..i]).to_ascii_lowercase();
        let mut j = i;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        let mut value = String::new();
        if j < b.len() && b[j] == b'=' {
            j += 1;
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < b.len() && (b[j] == b'"' || b[j] == b'\'') {
                let q = b[j];
                let vs = j + 1;
                let mut k = vs;
                while k < b.len() && b[k] != q {
                    k += 1;
                }
                value = String::from_utf8_lossy(&b[vs..k]).into_owned();
                i = (k + 1).min(b.len());
            } else {
                let vs = j;
                let mut k = vs;
                while k < b.len() && !b[k].is_ascii_whitespace() {
                    k += 1;
                }
                value = String::from_utf8_lossy(&b[vs..k]).into_owned();
                i = k;
            }
        }
        out.push((name, value));
    }
    out
}

/// The visible text of a fragment of markup: tags removed, a few entities decoded, whitespace
/// collapsed.
pub fn text_of(markup: &str) -> String {
    let mut plain = String::with_capacity(markup.len());
    let mut in_tag = false;
    for c in markup.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                plain.push(' ');
            }
            _ if !in_tag => plain.push(c),
            _ => {}
        }
    }
    let plain = plain
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'");
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The visible text of a whole document: scripts, styles, noscript and comments left out.
pub fn visible_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut kept = String::with_capacity(html.len());
    let mut i = 0usize;
    while i < html.len() {
        let next = ["<script", "<style", "<noscript", "<!--"]
            .iter()
            .filter_map(|p| lower.get(i..).and_then(|s| s.find(p)).map(|k| i + k))
            .min();
        let Some(at) = next else {
            kept.push_str(html.get(i..).unwrap_or(""));
            break;
        };
        kept.push_str(html.get(i..at).unwrap_or(""));
        let tail = &lower[at..];
        i = if tail.starts_with("<!--") {
            tail.find("-->").map_or(html.len(), |p| at + p + 3)
        } else {
            let end_tag = if tail.starts_with("<script") {
                "</script"
            } else if tail.starts_with("<style") {
                "</style"
            } else {
                "</noscript"
            };
            match tail.find(end_tag) {
                Some(p) => {
                    let from = at + p + end_tag.len();
                    lower[from..].find('>').map_or(html.len(), |q| from + q + 1)
                }
                None => html.len(),
            }
        };
    }
    text_of(&kept)
}

/// The accessible name of an anchor: its text, then an image's alt text inside it, then its
/// `aria-label` or `title`. Empty when none of them carries words.
pub fn anchor_name(a: &El, html: &str) -> String {
    let inner = a.inner(html);
    let text = text_of(inner);
    if !text.is_empty() {
        return text;
    }
    for child in elements(inner) {
        let label = match child.name.as_str() {
            "img" => child.attr("alt"),
            "svg" => child.attr("aria-label"),
            _ => None,
        };
        if let Some(v) = label.map(str::trim).filter(|v| !v.is_empty()) {
            return v.to_string();
        }
    }
    ["aria-label", "title"]
        .iter()
        .filter_map(|k| a.attr(k))
        .map(str::trim)
        .find(|v| !v.is_empty())
        .unwrap_or("")
        .to_string()
}

/// Percent-decode a string. Invalid escapes are kept as they are.
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nests_and_closes_elements() {
        let html = "<nav><a href='/x'>X</a></nav><p><a href=/y>Y</a></p>";
        let els = elements(html);
        let names: Vec<&str> = els.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["nav", "a", "p", "a"]);
        assert!(els[1].chrome, "link inside nav is chrome");
        assert!(!els[3].chrome, "link outside landmarks is content");
        assert_eq!(els[1].inner(html), "X");
        assert_eq!(els[3].attr("href"), Some("/y"));
    }

    #[test]
    fn keeps_attribute_whitespace_and_skips_scripts_and_comments() {
        let html = "<!-- <a href=\"/hidden\"> --><script>var a = '<a href=\"/js\">';</script>\
                    <a href=\" /spaced \">x</a><noscript><a href=\"/ns\">n</a></noscript>";
        let els = elements(html);
        let anchors: Vec<&El> = els.iter().filter(|e| e.name == "a").collect();
        assert_eq!(anchors.len(), 1, "only the real anchor is read");
        assert_eq!(anchors[0].attr("href"), Some(" /spaced "));
    }

    #[test]
    fn an_anchor_closes_the_one_before_it() {
        let html = r#"<a href="/a">one <b>bold</a><a href="/b">two</a>"#;
        let anchors: Vec<El> = elements(html)
            .into_iter()
            .filter(|e| e.name == "a")
            .collect();
        assert_eq!(text_of(anchors[0].inner(html)), "one bold");
        assert_eq!(text_of(anchors[1].inner(html)), "two");
    }

    #[test]
    fn unclosed_markup_stays_bounded() {
        let html = "<div>".repeat(5_000) + &"<a href=\"/x\">x</a>".repeat(2_000);
        let els = elements(&html);
        assert!(els.len() >= 2_000);
        assert!(els
            .iter()
            .all(|e| e.close <= html.len() && e.open <= e.body));
    }

    #[test]
    fn quoted_gt_does_not_end_the_tag() {
        let els = elements(r#"<img alt="a > b" src="x.png">"#);
        assert_eq!(els[0].attr("alt"), Some("a > b"));
        assert_eq!(els[0].attr("src"), Some("x.png"));
    }

    #[test]
    fn malformed_markup_does_not_panic() {
        for html in [
            "<",
            "<a href=",
            "<a",
            "</",
            "<!--",
            "<é>",
            "<a href=\"x",
            "",
        ] {
            let _ = elements(html);
            let _ = visible_text(html);
        }
    }

    #[test]
    fn accessible_names_fall_back_in_order() {
        let html = r#"<a href="/a"><img alt="Chart"></a><a href="/b" aria-label="Open"></a><a href="/c"></a>"#;
        let els: Vec<El> = elements(html)
            .into_iter()
            .filter(|e| e.name == "a")
            .collect();
        assert_eq!(anchor_name(&els[0], html), "Chart");
        assert_eq!(anchor_name(&els[1], html), "Open");
        assert_eq!(anchor_name(&els[2], html), "");
    }

    #[test]
    fn visible_text_drops_scripts_and_styles() {
        let text = visible_text("<p>Hi&nbsp;there</p><script>x()</script><style>p{}</style>!");
        assert_eq!(text, "Hi there !");
    }

    #[test]
    fn percent_decode_handles_valid_and_invalid_escapes() {
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }
}
