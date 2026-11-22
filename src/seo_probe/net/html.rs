//! Small, bounded tag scanner for the few head and body signals the network facts need
//! (manifest and AMP links, subresource URLs, the AMP marker on `<html>`). Text and title
//! analysis goes through `crate::seo::analyze`, not through this file.

/// Upper bound on the bytes one start tag may span before the scanner gives up on it.
const MAX_TAG_BYTES: usize = 4096;

/// The attribute lists of every `<name ...>` start tag in `html`, in document order. Names are
/// lowercased; values are returned raw (only the surrounding quotes are removed). Malformed
/// or unterminated tags are skipped rather than failing the scan.
pub(super) fn start_tags(html: &str, name: &str) -> Vec<Vec<(String, String)>> {
    let lower = html.to_ascii_lowercase();
    let needle = format!("<{}", name.to_ascii_lowercase());
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(found) = lower.get(from..).and_then(|rest| rest.find(&needle)) {
        let start = from + found;
        let after = start + needle.len();
        from = after;
        // The name must end at a delimiter, so `<linker` does not match `<link`.
        let delimited = matches!(
            lower.as_bytes().get(after),
            Some(b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/')
        );
        if !delimited {
            continue;
        }
        let window_end = (start + MAX_TAG_BYTES).min(html.len());
        let Some(window) = html.get(after..window_end) else {
            continue;
        };
        if let Some(attrs) = parse_attrs(window) {
            out.push(attrs);
        }
    }
    out
}

/// The raw value of attribute `name` in one tag's attribute list, or `None`.
pub(super) fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

/// The `href` of the first tag whose `rel` attribute, split on whitespace, contains `rel`
/// (compared case-insensitively). Empty `href` values are skipped.
pub(super) fn href_for_rel(tags: &[Vec<(String, String)>], rel: &str) -> Option<String> {
    tags.iter().find_map(|attrs| {
        let has_rel = attr(attrs, "rel")?
            .split_whitespace()
            .any(|token| token.eq_ignore_ascii_case(rel));
        let href = attr(attrs, "href")?.trim();
        (has_rel && !href.is_empty()).then(|| href.to_string())
    })
}

/// Whether the document's `<html>` start tag carries the AMP marker: a bare `amp` attribute or
/// the lightning-bolt form `⚡`.
pub(super) fn has_amp_marker(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    let Some(start) = lower.find("<html") else {
        return false;
    };
    let Some(rest) = html.get(start..) else {
        return false;
    };
    let end = rest.find('>').unwrap_or(rest.len()).min(MAX_TAG_BYTES);
    let Some(tag) = rest.get(..end) else {
        return false;
    };
    tag.contains('⚡')
        || tag
            .split_whitespace()
            .skip(1)
            .any(|token| token.eq_ignore_ascii_case("amp") || token.to_ascii_lowercase().starts_with("amp="))
}

/// Parses the attributes of a tag whose body starts at `window` and ends at the first `>`
/// outside quotes. Returns `None` when the tag never closes inside the window.
fn parse_attrs(window: &str) -> Option<Vec<(String, String)>> {
    let bytes = window.as_bytes();
    let mut i = 0;
    let mut attrs = Vec::new();
    loop {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        match bytes.get(i)? {
            b'>' => return Some(attrs),
            b'<' => return None,
            _ => {}
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && !matches!(bytes[i], b'=' | b'>' | b'/')
        {
            i += 1;
        }
        let name = window.get(name_start..i)?.to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if bytes.get(i) == Some(&b'=') {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            match bytes.get(i)? {
                quote @ (b'"' | b'\'') => {
                    let quote = *quote;
                    i += 1;
                    let value_start = i;
                    while i < bytes.len() && bytes[i] != quote {
                        i += 1;
                    }
                    value = window.get(value_start..i)?.to_string();
                    i += 1;
                }
                _ => {
                    let value_start = i;
                    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                        i += 1;
                    }
                    value = window.get(value_start..i)?.to_string();
                }
            }
        }
        if !name.is_empty() {
            attrs.push((name, value));
        }
    }
}
