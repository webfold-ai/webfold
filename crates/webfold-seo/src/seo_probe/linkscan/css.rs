//! URLs that CSS text names: `@import` targets (stylesheets) and `url(...)` sources inside
//! `@font-face` blocks (fonts). Facts only. Relative references are returned as written; the caller
//! resolves them against the stylesheet's own URL.

/// References read from one stylesheet, at most.
const MAX_REFS: usize = 200;

/// Every `@import` target and every `@font-face` source of `css`, in document order, as `(kind, raw)`.
/// `data:` URLs are skipped. Never fails: malformed CSS yields fewer references.
pub fn refs(css: &str) -> Vec<(&'static str, String)> {
    let lower = css.to_ascii_lowercase();
    let mut out: Vec<(&'static str, String)> = Vec::new();
    let mut at = 0usize;
    while out.len() < MAX_REFS {
        let Some(found) = lower[at..].find('@') else {
            break;
        };
        let pos = at + found;
        let rest = &lower[pos..];
        if rest.starts_with("@import") {
            if let Some((raw, end)) = import_target(css, pos + "@import".len()) {
                push_ref(&mut out, "stylesheet", raw);
                at = end;
                continue;
            }
        } else if rest.starts_with("@font-face") {
            if let Some((block_start, block_end)) = block_at(&lower, pos) {
                for raw in urls_in(&css[block_start..block_end], &lower[block_start..block_end]) {
                    push_ref(&mut out, "font", raw);
                }
                at = block_end;
                continue;
            }
        }
        at = pos + 1;
    }
    out
}

fn push_ref(out: &mut Vec<(&'static str, String)>, kind: &'static str, raw: String) {
    if out.len() < MAX_REFS && !raw.is_empty() && !raw.starts_with("data:") {
        out.push((kind, raw));
    }
}

/// The target of an `@import` whose arguments start at `from`: `url(...)`, or a quoted string.
/// Returns the target and the offset just past it.
fn import_target(css: &str, from: usize) -> Option<(String, usize)> {
    let rest = css.get(from..)?;
    let skipped = rest.len() - rest.trim_start().len();
    let start = from + skipped;
    let lower_rest = css.get(start..)?.to_ascii_lowercase();
    if lower_rest.starts_with("url(") {
        return read_url(css, start);
    }
    let quote = css[start..].chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner_start = start + 1;
    let close = css[inner_start..].find(quote)? + inner_start;
    Some((css[inner_start..close].trim().to_string(), close + 1))
}

/// The argument of a `url(` at `at` (case-insensitive), quotes removed. Returns it and the offset
/// just past the closing `)`.
fn read_url(css: &str, at: usize) -> Option<(String, usize)> {
    let open = at + "url(".len();
    let close = css.get(open..)?.find(')')? + open;
    let raw = css[open..close]
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim()
        .to_string();
    Some((raw, close + 1))
}

/// Every `url(...)` argument inside one block, quotes removed. `lower` is the lowercase copy of
/// `text`, with the same byte offsets.
fn urls_in(text: &str, lower: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(found) = lower[from..].find("url(") {
        let at = from + found;
        match read_url(text, at) {
            Some((raw, end)) => {
                out.push(raw);
                from = end;
            }
            None => break,
        }
    }
    out
}

/// The `{ ... }` block that follows the at-rule at `at`: its inner start and end offsets.
fn block_at(lower: &str, at: usize) -> Option<(usize, usize)> {
    let open = at + lower[at..].find('{')?;
    let close = open + lower[open..].find('}')?;
    Some((open + 1, close))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_and_font_face_urls_are_read() {
        let css = r#"@import url("base.css"); @import 'print.css' print;
            @font-face { font-family: X; src: url(/f/x.woff2) format("woff2"), url('/f/x.woff') format("woff"); }
            .a { background: url(/bg.png); }"#;
        let got = refs(css);
        assert_eq!(
            got,
            vec![
                ("stylesheet", "base.css".to_string()),
                ("stylesheet", "print.css".to_string()),
                ("font", "/f/x.woff2".to_string()),
                ("font", "/f/x.woff".to_string()),
            ]
        );
    }

    #[test]
    fn plain_css_and_data_urls_give_nothing() {
        assert!(refs(".a { color: red; background: url(/bg.png); }").is_empty());
        assert!(refs("@font-face { src: url(data:font/woff2;base64,AA); }").is_empty());
        assert!(refs("@import url(\"unterminated").is_empty());
    }
}
