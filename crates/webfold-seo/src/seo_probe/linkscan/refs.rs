//! URL helpers for the link collectors: resolving references the way the crawl does, and
//! rejecting references that are not http(s) fetches.

use crate::crawl_plan::resolve;

/// Split a reference at its first `#`. The fragment is `None` when there is none.
pub fn split_fragment(s: &str) -> (&str, Option<&str>) {
    match s.find('#') {
        Some(i) => (&s[..i], Some(&s[i + 1..])),
        None => (s, None),
    }
}

/// Resolve a raw reference against the absolute `base`. The result is an http(s) URL without a
/// fragment. `None` for empty, fragment-only, `mailto:`, `javascript:`, `data:` and similar
/// references, and for anything that does not resolve to http(s).
pub fn resolve_ref(base: &str, raw: &str) -> Option<String> {
    let (path, _) = split_fragment(raw.trim());
    let path = path.trim();
    if path.is_empty() {
        return None;
    }
    if let Some(colon) = path.find(':') {
        let scheme = &path[..colon];
        let scheme_like = !scheme.is_empty()
            && scheme
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.'));
        if scheme_like && !path.contains("://") {
            return None;
        }
    }
    let absolute = resolve(base, path)?;
    let lower = absolute.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://")).then_some(absolute)
}

/// Decode `%XX` escapes. Invalid escapes are kept as written.
pub fn percent_decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The URL without its fragment.
pub fn strip_fragment(url: &str) -> &str {
    split_fragment(url).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_http_and_rejects_other_schemes() {
        let base = "https://ex.test/dir/page";
        assert_eq!(
            resolve_ref(base, "../a.html#x").as_deref(),
            Some("https://ex.test/a.html")
        );
        assert_eq!(resolve_ref(base, "#top"), None);
        assert_eq!(resolve_ref(base, "mailto:a@b.test"), None);
        assert_eq!(resolve_ref(base, "javascript:void(0)"), None);
        assert_eq!(resolve_ref(base, "data:image/png;base64,AAAA"), None);
        assert_eq!(resolve_ref(base, "ftp://ex.test/x"), None);
        assert_eq!(
            resolve_ref(base, "//cdn.test/x.js").as_deref(),
            Some("https://cdn.test/x.js")
        );
    }

    #[test]
    fn decodes_percent_escapes() {
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("bad%zz"), "bad%zz");
        assert_eq!(percent_decode("end%2"), "end%2");
        assert_eq!(percent_decode("%"), "%");
    }
}
