//! Forgiving tag scanner over raw HTML for the link collectors. It never fails: malformed markup
//! yields fewer or looser tokens. Every offset is a byte offset that lands on an ASCII delimiter
//! or the end of input, so slicing the source at offsets is always on a character boundary.

/// One start or end tag. Names and attribute names are lowercase; values are entity-decoded.
#[derive(Debug, Clone)]
pub struct Tag {
    pub name: String,
    /// First occurrence of each attribute name, in source order.
    pub attrs: Vec<(String, String)>,
    /// True for `<x ... />`.
    pub self_closing: bool,
}

impl Tag {
    /// The value of attribute `name` (lowercase), when present.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// One lexical token. `Raw` is the body of a `<script>` or `<style>` element, never parsed as markup.
#[derive(Debug, Clone)]
pub enum Token<'a> {
    Open(Tag),
    Close(Tag),
    Text(&'a str),
    Raw(&'a str),
}

/// Split `html` into tokens. Comments, doctypes and processing instructions are dropped.
pub fn tokenize(html: &str) -> Vec<Token<'_>> {
    let b = html.as_bytes();
    let n = b.len();
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < n {
        let Some(rel) = html[pos..].find('<') else {
            out.push(Token::Text(&html[pos..]));
            break;
        };
        let lt = pos + rel;
        if lt > pos {
            out.push(Token::Text(&html[pos..lt]));
        }
        let next = b.get(lt + 1).copied().unwrap_or(0);
        let after = b.get(lt + 2).copied().unwrap_or(0);
        if html[lt..].starts_with("<!--") {
            pos = match html[lt + 4..].find("-->") {
                Some(e) => lt + 4 + e + 3,
                None => n,
            };
        } else if next.is_ascii_alphabetic() {
            let name_end = scan_name(b, lt + 1);
            let name = html[lt + 1..name_end].to_ascii_lowercase();
            let (attrs, end, self_closing) = parse_attrs(html, name_end);
            let raw_text = name == "script" || name == "style";
            let tag = Tag {
                name: name.clone(),
                attrs,
                self_closing,
            };
            out.push(Token::Open(tag));
            pos = end;
            if raw_text && !self_closing {
                let close = find_ci(b, pos, format!("</{name}").as_bytes()).unwrap_or(n);
                if close > pos {
                    out.push(Token::Raw(&html[pos..close]));
                }
                pos = close;
            }
        } else if next == b'/' && after.is_ascii_alphabetic() {
            let name_end = scan_name(b, lt + 2);
            let name = html[lt + 2..name_end].to_ascii_lowercase();
            let end = html[name_end..].find('>').map_or(n, |e| name_end + e + 1);
            out.push(Token::Close(Tag {
                name,
                attrs: Vec::new(),
                self_closing: false,
            }));
            pos = end;
        } else if next == b'!' || next == b'?' {
            pos = html[lt..].find('>').map_or(n, |e| lt + e + 1);
        } else {
            // A literal `<` in text.
            out.push(Token::Text("<"));
            pos = lt + 1;
        }
    }
    out
}

fn scan_name(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b':' | b'_')) {
        i += 1;
    }
    i
}

fn is_ws(c: u8) -> bool {
    c.is_ascii_whitespace()
}

/// Attributes of the tag whose name ends at `i`. Returns the attributes, the offset just past the
/// closing `>` (or the end of input) and whether the tag was self-closing.
fn parse_attrs(html: &str, mut i: usize) -> (Vec<(String, String)>, usize, bool) {
    let b = html.as_bytes();
    let n = b.len();
    let mut attrs: Vec<(String, String)> = Vec::new();
    loop {
        while i < n && (is_ws(b[i]) || b[i] == b'/') {
            i += 1;
        }
        if i >= n {
            return (attrs, n, false);
        }
        if b[i] == b'>' {
            let self_closing = i > 0 && b[i - 1] == b'/';
            return (attrs, i + 1, self_closing);
        }
        let key_start = i;
        while i < n && !is_ws(b[i]) && !matches!(b[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        if i == key_start {
            // A stray `=` or quote: skip the byte.
            i += 1;
            continue;
        }
        let key = html[key_start..i].to_ascii_lowercase();
        let mut j = i;
        while j < n && is_ws(b[j]) {
            j += 1;
        }
        let value = if j < n && b[j] == b'=' {
            j += 1;
            while j < n && is_ws(b[j]) {
                j += 1;
            }
            if j < n && (b[j] == b'"' || b[j] == b'\'') {
                let quote = b[j];
                let vs = j + 1;
                let ve = (vs..n).find(|&k| b[k] == quote).unwrap_or(n);
                i = (ve + 1).min(n);
                decode_entities(&html[vs..ve])
            } else {
                let vs = j;
                while j < n && !is_ws(b[j]) && b[j] != b'>' {
                    j += 1;
                }
                i = j;
                decode_entities(&html[vs..j])
            }
        } else {
            String::new()
        };
        if !attrs.iter().any(|(k, _)| *k == key) {
            attrs.push((key, value));
        }
    }
}

/// Case-insensitive search for an ASCII `needle` at or after `from`.
fn find_ci(b: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || b.len() < needle.len() {
        return None;
    }
    (from..=b.len() - needle.len()).find(|&i| b[i..i + needle.len()].eq_ignore_ascii_case(needle))
}

/// The named entities that occur in URLs and link text, plus `&amp;` last so that `&amp;lt;`
/// decodes to the literal text `&lt;`.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_attributes_quoted_and_bare() {
        let toks = tokenize(r#"<a HREF="/x?a=1&amp;b=2" rel=nofollow data-x>t</a>"#);
        let Token::Open(tag) = &toks[0] else {
            panic!("expected open tag: {toks:?}");
        };
        assert_eq!(tag.name, "a");
        assert_eq!(tag.attr("href"), Some("/x?a=1&b=2"));
        assert_eq!(tag.attr("rel"), Some("nofollow"));
        assert_eq!(tag.attr("data-x"), Some(""));
    }

    #[test]
    fn script_body_is_raw_text() {
        let toks = tokenize("<script>if (a < b) { location.href = '/x' }</script><p>hi</p>");
        assert!(toks
            .iter()
            .any(|t| matches!(t, Token::Raw(r) if r.contains("location.href"))));
    }

    #[test]
    fn comments_and_unterminated_input_do_not_panic() {
        for html in ["<!-- open", "<a href=\"x", "<<<>>>", "<a href='é'>ü</a", "</", "<"] {
            let _ = tokenize(html);
        }
    }
}
