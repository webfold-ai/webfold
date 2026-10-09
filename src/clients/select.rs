//! web/select — the universal selector over the HTML token stream.
//!
//! `to_blocks` (in mod.rs) lifts an HTML page to a `Vec<Block>`: text strings and their
//! links, chrome dropped. That lift is *too coarse* for a feed bridge: a feed needs
//! *structured items* at known coordinates on the page, not "every paragraph." The
//! selector is the **applicative** that decides which tokens survive (`UniversalEncoding`
//! fact 3 — `applicative_is_the_only_freedom`: the meaning depends on the applicative and
//! only on it). One selector primitive subsumes every per-site RSS-Bridge selector:
//! tag, classes, id, attribute equality, and any combination joined by `>` for ancestry.
//!
//! Scope (Axiom XXII, subtract don't add): the supported CSS subset is `tag.cls.cls#id
//! [attr="value"] > tag.cls …` — the form 90%+ of real scraping selectors take. The
//! remaining 10% (`:has`, `:not`, `:nth-child`, complex attribute matching) is the
//! Being-bias zoo — leave it to a real CSS engine when needed, don't carry a hand-rolled
//! parser for it here.

/// A single HTML token — the universal HTML stream surface.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub kind: TokenKind,
}

/// What kind of HTML token this is. `Open` is `<tag …>`, `Close` is `</tag>`,
/// `Text` is content between tags, `SelfClose` is `<tag … />`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    Open,
    Close,
    SelfClose,
    Text,
}

/// One step in a selector path. `class_in` are matched one-of (`token has at least one`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Step {
    pub tag: Option<String>,
    pub class_in: Vec<String>,
    pub id_eq: Option<String>,
    pub attr_eq: Vec<(String, String)>,
}

impl Step {
    /// `pub` so the bridges can drive the predicate (otherwise the privacy hits
    /// css.rs's `s.matches(&toks[i])` call).
    pub fn matches(&self, t: &Token) -> bool {
        if t.kind != TokenKind::Open && t.kind != TokenKind::SelfClose {
            return false;
        }
        if let Some(tag) = &self.tag {
            if !t.tag.eq_ignore_ascii_case(tag) {
                return false;
            }
        }
        if let Some(id) = &self.id_eq {
            let actual = t
                .attrs
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("id"))
                .map(|(_, v)| v.as_str());
            if actual != Some(id.as_str()) {
                return false;
            }
        }
        for cls in &self.class_in {
            let classes = t
                .attrs
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("class"))
                .map(|(_, v)| v.as_str())
                .unwrap_or("");
            if !classes.split_whitespace().any(|c| c == cls) {
                return false;
            }
        }
        for (k, v) in &self.attr_eq {
            let ok = t.attrs.iter().any(|(ak, av)| {
                ak.eq_ignore_ascii_case(k) && av.as_str() == v.as_str()
            });
            if !ok {
                return false;
            }
        }
        true
    }
    /// Parse a CSS-subset step string (the `tag.cls.cls#id[attr="v"]` form).
    pub fn parse(s: &str) -> Option<Self> {
        crate::web::select::parse_step_public(s)
    }
}

/// A selector path: a sequence of `Step`s joined by `>`. `> article > a` means
/// `article` inside the previously-matched element; `article a` (no `>`) means
/// `a` anywhere inside the previously-matched element's subtree.
#[derive(Debug, Clone, Default)]
pub struct Pattern {
    pub steps: Vec<Step>,
    pub descendant: bool,
}

impl Pattern {
    /// Parse a CSS-subset selector. Recognised: `tag.cls.cls#id [attr="v"]` per step,
    /// `>` for direct-child, whitespace for descendant. Returns `None` on parse error.
    pub fn parse(s: &str) -> Option<Self> {
        let mut pat = Pattern { steps: Vec::new(), descendant: false };
        // Split on `>` (direct child) AND whitespace (descendant). The matcher
        // (`match_path`) scans the whole subtree for each subsequent step either
        // way, so both separators become a sequence of steps here.
        for raw in s.split('>').flat_map(|seg| seg.split_whitespace()) {
            pat.steps.push(parse_step(raw)?);
        }
        if pat.steps.is_empty() {
            return None;
        }
        Some(pat)
    }
}

fn parse_step(s: &str) -> Option<Step> {
    let mut step = Step::default();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'.' => {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() && is_ident_byte(bytes[end]) {
                    end += 1;
                }
                let cls = s.get(start..end)?;
                step.class_in.push(cls.to_string());
                i = end;
            }
            b'#' => {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() && is_ident_byte(bytes[end]) {
                    end += 1;
                }
                step.id_eq = Some(s.get(start..end)?.to_string());
                i = end;
            }
            b'[' => {
                let close = s[i..].find(']')?;
                let inside = &s[i + 1..i + close];
                let (k, v) = inside.split_once('=')?;
                let v = v.trim().trim_matches('"').trim_matches('\'');
                step.attr_eq.push((k.trim().to_string(), v.to_string()));
                i = i + close + 1;
            }
            c if is_ident_byte(c) => {
                let start = i;
                let mut end = i;
                while end < bytes.len() && is_ident_byte(bytes[end]) {
                    end += 1;
                }
                let tag = s.get(start..end)?.to_string();
                if step.tag.is_some() {
                    // Two bare tags in one step is malformed: `div span` requires `>`.
                    return None;
                }
                step.tag = Some(tag);
                i = end;
            }
            c if c.is_ascii_whitespace() => i += 1,
            _ => return None,
        }
    }
    Some(step)
}

/// `pub` mirror for the bridge crate's caller-side usage.
pub fn parse_step_public(s: &str) -> Option<Step> { parse_step(s) }

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// Walk a token stream and find every token whose ancestry matches `pat`.
/// Returns the matched `Open` token indices (one per item).
pub fn find_all(tokens: &[Token], pat: &Pattern) -> Vec<usize> {
    let mut hits = Vec::new();
    let n = tokens.len();
    let mut i = 0;
    while i < n {
        if matches_first_step(&tokens[i], pat.steps.first()) {
            // Try to match the full path at i.
            if let Some(end) = match_path(tokens, i, pat) {
                hits.push(i);
                i = end;
                continue;
            }
        }
        i += 1;
    }
    hits
}

fn matches_first_step(t: &Token, step: Option<&Step>) -> bool {
    match step {
        Some(s) => s.matches(t),
        None => false,
    }
}

fn match_path(tokens: &[Token], start: usize, pat: &Pattern) -> Option<usize> {
    // Find the matching Open/Close pair for `tokens[start]`, then descend.
    let open = &tokens[start];
    if open.kind != TokenKind::Open && open.kind != TokenKind::SelfClose {
        return None;
    }
    if pat.steps.len() == 1 {
        return Some(if open.kind == TokenKind::SelfClose { start + 1 } else { close_index(tokens, start)? + 1 });
    }
    // For a `>` step sequence, the next step's match must appear DIRECTLY inside
    // this open's subtree (at depth open+1 only). For descendant, anywhere inside.
    let mut depth = 1usize;
    let mut i = start + 1;
    let end_close = if open.kind == TokenKind::SelfClose { start } else { close_index(tokens, start)? };
    let next_step_idx = 1usize;
    while i <= end_close {
        let tok = &tokens[i];
        match tok.kind {
            TokenKind::Open => {
                if next_step_idx < pat.steps.len() && pat.steps[next_step_idx].matches(tok) {
                    // Try the rest of the path from here.
                    if pat.steps.len() - 1 == next_step_idx {
                        return Some(i + 1);
                    }
                    if let Some(rest_end) = match_path(tokens, i, &Pattern {
                        steps: pat.steps[next_step_idx..].to_vec(),
                        descendant: pat.descendant,
                    }) {
                        return Some(rest_end);
                    }
                }
                depth += 1;
            }
            TokenKind::Close => {
                depth -= 1;
                if depth == 0 { break; }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn close_index(tokens: &[Token], open_at: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut i = open_at + 1;
    while i < tokens.len() {
        match tokens[i].kind {
            TokenKind::Open => depth += 1,
            TokenKind::SelfClose => {}
            TokenKind::Close => {
                depth -= 1;
                if depth == 0 { return Some(i); }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// `pub` mirror — bridges need to know the token index of the matching close.
pub fn close_index_for(tokens: &[Token], open_at: usize) -> Option<usize> { close_index(tokens, open_at) }

/// Lift an HTML byte stream to a token stream — format-agnostic in (the universal
/// decoder's lift step). Safe to call on malformed HTML; it will simply emit whatever
/// tags it sees.
pub fn tokenize(html: &str) -> Vec<Token> {
    let bytes = html.as_bytes();
    let mut out: Vec<Token> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            // Accumulate text until next `<`.
            let start = i;
            while i < bytes.len() && bytes[i] != b'<' { i += 1; }
            let text = String::from_utf8_lossy(&bytes[start..i]).to_string();
            if !text.trim().is_empty() {
                out.push(Token { tag: String::new(), attrs: Vec::new(), text, kind: TokenKind::Text });
            }
            continue;
        }
        // Parse a tag starting at `i` (which is `<`).
        let tag_start = i + 1;
        let mut j = tag_start;
        let mut self_close = false;
        // Scan forward to find `>`.
        while j < bytes.len() && bytes[j] != b'>' {
            if bytes[j] == b'/' && j + 1 < bytes.len() && bytes[j + 1] == b'>' {
                self_close = true;
                j += 1;
                break;
            }
            j += 1;
        }
        if j >= bytes.len() { break; }
        let raw = &bytes[tag_start..j];
        // raw is the inside-of-tag body — may start with `/` (close), or be empty.
        if raw.first() == Some(&b'/') {
            let tag = String::from_utf8_lossy(&raw[1..]).trim().to_string().to_ascii_lowercase();
            out.push(Token { tag, attrs: Vec::new(), text: String::new(), kind: TokenKind::Close });
        } else if raw.last() == Some(&b'/') {
            let body = &raw[..raw.len() - 1];
            let (tag, attrs) = parse_tag_body(body);
            out.push(Token { tag, attrs, text: String::new(), kind: TokenKind::SelfClose });
        } else {
            let (tag, attrs) = parse_tag_body(raw);
            out.push(Token { tag, attrs, text: String::new(), kind: TokenKind::Open });
        }
        i = j + 1;
        let _ = self_close;
    }
    out
}

fn parse_tag_body(body: &[u8]) -> (String, Vec<(String, String)>) {
    let body = std::str::from_utf8(body).unwrap_or("");
    let body = body.trim();
    let mut parts = body.splitn(2, char::is_whitespace);
    let tag = parts.next().unwrap_or("").to_ascii_lowercase();
    let rest = parts.next().unwrap_or("");
    let attrs = parse_attrs(rest);
    (tag, attrs)
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() { chars.next(); continue; }
        let mut name = String::new();
        while let Some(&c) = chars.peek() {
            if c == '=' || c.is_whitespace() { break; }
            name.push(c);
            chars.next();
        }
        if name.is_empty() { break; }
        let mut value = String::new();
        if chars.peek() == Some(&'=') {
            chars.next();
            if chars.peek() == Some(&'"') || chars.peek() == Some(&'\'') {
                let quote = chars.next().unwrap();
                for c in chars.by_ref() {
                    if c == quote { break; }
                    value.push(c);
                }
            } else {
                while let Some(&c) = chars.peek() {
                    if c.is_whitespace() { break; }
                    value.push(c);
                    chars.next();
                }
            }
        }
        out.push((name, value));
    }
    out
}

/// Concatenate all text tokens strictly inside the (open_at, close_at) pair, joined by spaces.
pub fn inner_text(tokens: &[Token], open_at: usize) -> String {
    let close = close_index(tokens, open_at).unwrap_or(tokens.len());
    let mut out = String::new();
    let mut depth = 0usize;
    for (idx, t) in tokens.iter().enumerate().take(close + 1).skip(open_at + 1) {
        // The token AT `close` is the container's own close tag — it must not be
        // processed (depth is already 0 by then, so a Close would underflow).
        if idx == close { break; }
        match t.kind {
            TokenKind::Text => {
                // Every text token strictly inside the pair — direct children
                // (depth 0) and nested (`<b>bold</b>` at depth 2) alike; the
                // container's own close tag was already excluded above.
                if !out.is_empty() && !out.ends_with(char::is_whitespace) {
                    out.push(' ');
                }
                out.push_str(t.text.trim());
            }
            TokenKind::Open => depth += 1,
            TokenKind::Close => depth -= 1,
            TokenKind::SelfClose => {}
        }
    }
    out.trim().to_string()
}

/// Get the first value of attribute `name` on a token's open tag.
pub fn attr<'a>(t: &'a Token, name: &str) -> Option<&'a str> {
    t.attrs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenize_extracts_open_close_text() {
        let t = tokenize("<p>hello <b>world</b></p>");
        assert!(t.iter().any(|x| x.kind == TokenKind::Open && x.tag == "p"));
        assert!(t.iter().any(|x| x.kind == TokenKind::Text && x.text.contains("hello")));
        assert!(t.iter().any(|x| x.kind == TokenKind::Open && x.tag == "b"));
        assert!(t.iter().any(|x| x.kind == TokenKind::Close && x.tag == "p"));
    }

    #[test]
    fn tokenize_preserves_attrs() {
        let t = tokenize(r#"<a href="https://example.com/x" rel="noopener">x</a>"#);
        let a = t.iter().find(|x| x.kind == TokenKind::Open && x.tag == "a").unwrap();
        assert_eq!(attr(a, "href"), Some("https://example.com/x"));
        assert_eq!(attr(a, "rel"), Some("noopener"));
    }

    #[test]
    fn parse_step_tag_class_id_attr() {
        let s = parse_step("article.post.featured#lead[data-id=\"42\"]").unwrap();
        assert_eq!(s.tag.as_deref(), Some("article"));
        assert_eq!(s.class_in, vec!["post", "featured"]);
        assert_eq!(s.id_eq.as_deref(), Some("lead"));
        assert_eq!(s.attr_eq, vec![("data-id".into(), "42".into())]);
    }

    #[test]
    fn find_all_matches_class_selector() {
        let html = r#"<article class="post"><a href="/a">A</a></article>
                       <article class="post"><a href="/b">B</a></article>
                       <article class="other"><a href="/c">C</a></article>"#;
        let toks = tokenize(html);
        let pat = Pattern::parse("article.post").unwrap();
        let hits = find_all(&toks, &pat);
        assert_eq!(hits.len(), 2);
    }

    #[test]
    fn inner_text_concatenates_leaf_text() {
        let html = "<article><h2>Title</h2><p>Body <b>bold</b> text.</p></article>";
        let toks = tokenize(html);
        let article_idx = toks.iter().position(|t| t.tag == "article" && t.kind == TokenKind::Open).unwrap();
        let text = inner_text(&toks, article_idx);
        assert!(text.contains("Title"));
        assert!(text.contains("Body"));
        assert!(text.contains("bold"));
    }
}
