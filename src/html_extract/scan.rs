//! Byte-level tag and attribute boundaries for the extraction scanner.

use super::{decode_entities, eqi};

#[path = "url.rs"]
mod url;
pub(super) use url::{effective_base, resolve_url};

/// Find an unquoted tag terminator. Quotes start only at an attribute value.
pub(super) fn tag_end(bytes: &[u8], from: usize) -> Option<usize> {
    let mut quote = None;
    let mut value_start = false;
    let mut unquoted = false;
    for (pos, &byte) in bytes.iter().enumerate().skip(from) {
        if let Some(delimiter) = quote {
            if byte == delimiter {
                quote = None;
            }
        } else if byte == b'>' {
            return Some(pos);
        } else if unquoted {
            if byte.is_ascii_whitespace() {
                unquoted = false;
            }
        } else if value_start {
            if !byte.is_ascii_whitespace() {
                value_start = false;
                if matches!(byte, b'\'' | b'"') {
                    quote = Some(byte);
                } else {
                    unquoted = true;
                }
            }
        } else if byte == b'=' {
            value_start = true;
        }
    }
    None
}

/// A raw-text closing name must end at whitespace, slash or a tag terminator.
/// Candidates are the positions of the name's first byte (always `<`), found by
/// SIMD `memchr`; only those positions are compared, so the scan is one pass.
pub(super) fn rawtext_end(bytes: &[u8], from: usize, name: &[u8]) -> Option<usize> {
    let (&first, _) = name.split_first()?;
    debug_assert!(!first.is_ascii_alphabetic());
    let mut at = from;
    while let Some(off) = memchr::memchr(first, &bytes[at..]) {
        let pos = at + off;
        let window = bytes.get(pos..pos + name.len() + 1)?;
        if window[..name.len()].eq_ignore_ascii_case(name)
            && (window[name.len()].is_ascii_whitespace()
                || matches!(window[name.len()], b'/' | b'>'))
        {
            return Some(pos);
        }
        at = pos + 1;
    }
    None
}

pub(super) fn has_attr_name(attrs: &[u8], key: &[u8]) -> bool {
    let n = attrs.len();
    let mut i = 0;
    while i < n {
        while i < n && attrs[i].is_ascii_whitespace() {
            i += 1;
        }
        let ks = i;
        while i < n
            && attrs[i] != b'='
            && !attrs[i].is_ascii_whitespace()
            && attrs[i] != b'/'
            && attrs[i] != b'>'
        {
            i += 1;
        }
        let k = &attrs[ks..i];
        if !k.is_empty() && eqi(k, key) {
            return true;
        }
        while i < n && attrs[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < n && attrs[i] == b'=' {
            i += 1;
            while i < n && attrs[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < n && (attrs[i] == b'"' || attrs[i] == b'\'') {
                let q = attrs[i];
                i += 1;
                while i < n && attrs[i] != q {
                    i += 1;
                }
                if i < n {
                    i += 1;
                }
            } else {
                while i < n && !attrs[i].is_ascii_whitespace() && attrs[i] != b'>' {
                    i += 1;
                }
            }
        } else if i == ks {
            i += 1;
        }
    }
    false
}

#[inline]
/// An ASCII-lowercased copy of a tag name no longer than eight bytes (every name the scanner
/// classifies fits), so classification is one `match` instead of a chain of case-insensitive compares.
#[inline]
pub(super) fn lower8(tag: &[u8]) -> Option<([u8; 8], usize)> {
    if tag.len() > 8 {
        return None;
    }
    let mut buf = [0u8; 8];
    for (slot, c) in buf.iter_mut().zip(tag) {
        *slot = c.to_ascii_lowercase();
    }
    Some((buf, tag.len()))
}

#[inline]
pub(super) fn is_void_tag(tag: &[u8]) -> bool {
    let Some((buf, n)) = lower8(tag) else {
        return false;
    };
    matches!(
        &buf[..n],
        b"area"
            | b"base"
            | b"br"
            | b"col"
            | b"embed"
            | b"hr"
            | b"img"
            | b"input"
            | b"link"
            | b"meta"
            | b"param"
            | b"source"
            | b"track"
            | b"wbr"
    )
}

pub(super) fn find_ci(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    let (&first, _) = pat.split_first()?;
    if first.is_ascii_alphabetic() {
        return b[from..]
            .windows(pat.len())
            .position(|w| w.eq_ignore_ascii_case(pat))
            .map(|p| p + from);
    }
    let mut at = from;
    while let Some(off) = memchr::memchr(first, &b[at..]) {
        let pos = at + off;
        if b.get(pos..pos + pat.len())?.eq_ignore_ascii_case(pat) {
            return Some(pos);
        }
        at = pos + 1;
    }
    None
}

/// Walk a raw attribute region once, in `attr_val`'s grammar. `f` receives each
/// name and its raw value (`None` for a bare name) and returns `true` to stop.
pub(super) fn for_each_attr<'a>(
    attrs: &'a [u8],
    mut f: impl FnMut(&'a [u8], Option<&'a [u8]>) -> bool,
) {
    let n = attrs.len();
    let mut i = 0;
    while i < n {
        while i < n && attrs[i].is_ascii_whitespace() {
            i += 1;
        }
        let ks = i;
        while i < n && attrs[i] != b'=' && !attrs[i].is_ascii_whitespace() && attrs[i] != b'/' {
            i += 1;
        }
        let k = &attrs[ks..i];
        while i < n && attrs[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < n && attrs[i] == b'=' {
            i += 1;
            while i < n && attrs[i].is_ascii_whitespace() {
                i += 1;
            }
            let (vs, ve);
            if i < n && (attrs[i] == b'"' || attrs[i] == b'\'') {
                let q = attrs[i];
                i += 1;
                vs = i;
                while i < n && attrs[i] != q {
                    i += 1;
                }
                ve = i;
                i += 1;
            } else {
                vs = i;
                while i < n && !attrs[i].is_ascii_whitespace() {
                    i += 1;
                }
                ve = i;
            }
            if f(k, Some(&attrs[vs..ve.min(n)])) {
                return;
            }
        } else {
            if !k.is_empty() && f(k, None) {
                return;
            }
            if i == ks {
                i += 1;
            }
        }
    }
}

/// Decode a raw attribute value; borrows when it is valid UTF-8 without entities.
pub(super) fn attr_text(raw: &[u8]) -> std::borrow::Cow<'_, str> {
    match std::str::from_utf8(raw) {
        Ok(text) if memchr::memchr(b'&', raw).is_none() => std::borrow::Cow::Borrowed(text),
        _ => std::borrow::Cow::Owned(decode_entities(&String::from_utf8_lossy(raw))),
    }
}

/// Extract one attribute value from the raw attr region (only for `a`/`img` — lazy, no full parse).
pub(super) fn attr_val(attrs: &[u8], key: &[u8]) -> String {
    let n = attrs.len();
    let mut i = 0;
    while i < n {
        while i < n && attrs[i].is_ascii_whitespace() {
            i += 1;
        }
        let ks = i;
        while i < n && attrs[i] != b'=' && !attrs[i].is_ascii_whitespace() && attrs[i] != b'/' {
            i += 1;
        }
        let k = &attrs[ks..i];
        while i < n && attrs[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < n && attrs[i] == b'=' {
            i += 1;
            while i < n && attrs[i].is_ascii_whitespace() {
                i += 1;
            }
            let (vs, ve);
            if i < n && (attrs[i] == b'"' || attrs[i] == b'\'') {
                let q = attrs[i];
                i += 1;
                vs = i;
                while i < n && attrs[i] != q {
                    i += 1;
                }
                ve = i;
                i += 1;
            } else {
                vs = i;
                while i < n && !attrs[i].is_ascii_whitespace() {
                    i += 1;
                }
                ve = i;
            }
            if eqi(k, key) {
                return decode_entities(&String::from_utf8_lossy(&attrs[vs..ve]));
            }
        } else if i == ks {
            i += 1;
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rawtext_end_needs_a_terminated_case_insensitive_name() {
        let src = b"x</scripts>< </SCRIPT\t>tail";
        assert_eq!(rawtext_end(src, 0, b"</script"), Some(13));
        assert_eq!(rawtext_end(src, 14, b"</script"), None);
        assert_eq!(rawtext_end(b"a</style/", 0, b"</style"), Some(1));
        assert_eq!(rawtext_end(b"a</style>", 2, b"</style"), None);
        // A name at the very end has no terminator byte yet.
        assert_eq!(rawtext_end(b"a</style", 0, b"</style"), None);
    }

    #[test]
    fn for_each_attr_reports_names_values_and_stops() {
        let attrs = br#" hidden ID="a b" id=second data-x = 'q"v' Type=x/y "#;
        let mut seen = Vec::new();
        for_each_attr(attrs, |key, value| {
            seen.push((key.to_vec(), value.map(<[u8]>::to_vec)));
            false
        });
        let seen: Vec<(&[u8], Option<&[u8]>)> = seen
            .iter()
            .map(|(k, v)| (k.as_slice(), v.as_deref()))
            .collect();
        assert_eq!(
            seen,
            [
                (&b"hidden"[..], None),
                (&b"ID"[..], Some(&b"a b"[..])),
                (&b"id"[..], Some(&b"second"[..])),
                (&b"data-x"[..], Some(&b"q\"v"[..])),
                (&b"Type"[..], Some(&b"x/y"[..])),
            ]
        );
        let mut calls = 0;
        for_each_attr(attrs, |_, _| {
            calls += 1;
            calls == 2
        });
        assert_eq!(calls, 2, "returning true stops the walk");
        // `attr_val` keeps first-value-wins on the same grammar.
        assert_eq!(attr_val(attrs, b"id"), "a b");
        assert_eq!(attr_text(b"a&amp;b"), "a&b");
        assert_eq!(attr_text(b"plain"), "plain");
    }
}

#[cfg(test)]
mod classify_tests {
    use super::*;

    /// The case-insensitive compare chains these `match`es replaced, kept as the reference.
    fn void_reference(tag: &[u8]) -> bool {
        [
            &b"area"[..],
            b"base",
            b"br",
            b"col",
            b"embed",
            b"hr",
            b"img",
            b"input",
            b"link",
            b"meta",
            b"param",
            b"source",
            b"track",
            b"wbr",
        ]
        .iter()
        .any(|t| tag.eq_ignore_ascii_case(t))
    }

    const NAMES: &[&str] = &[
        "area",
        "BASE",
        "Br",
        "col",
        "embed",
        "hr",
        "IMG",
        "input",
        "link",
        "meta",
        "param",
        "source",
        "track",
        "wbr",
        "p",
        "P",
        "li",
        "dt",
        "dd",
        "option",
        "optgroup",
        "tr",
        "TD",
        "th",
        "thead",
        "tbody",
        "tfoot",
        "rt",
        "rp",
        "colgroup",
        "body",
        "div",
        "span",
        "script",
        "NOSCRIPT",
        "template",
        "figure",
        "svg",
        "custom-element-name",
        "",
        "a",
        "x-y",
        "tbodyy",
        "optgroups",
    ];

    #[test]
    fn void_and_depth_classification_match_the_reference_chains() {
        let optional = [
            "p", "li", "dt", "dd", "option", "optgroup", "tr", "td", "th", "thead", "tbody",
            "tfoot", "rt", "rp", "colgroup", "body",
        ];
        for name in NAMES {
            let t = name.as_bytes();
            assert_eq!(is_void_tag(t), void_reference(t), "void {name}");
            let counts =
                !void_reference(t) && !optional.iter().any(|o| name.eq_ignore_ascii_case(o));
            assert_eq!(
                crate::html_extract::extraction_state::counts_toward_depth(t),
                counts,
                "depth {name}"
            );
        }
    }

    #[test]
    fn drop_tag_classification_is_case_insensitive_and_exact() {
        use crate::html_extract::DropTag;
        assert_eq!(DropTag::from_tag(b"SCRIPT"), Some(DropTag::Script));
        assert_eq!(DropTag::from_tag(b"Template"), Some(DropTag::Template));
        assert_eq!(DropTag::from_tag(b"noscript"), Some(DropTag::Noscript));
        for no in [
            "div",
            "scripts",
            "scrip",
            "",
            "custom-element-name",
            "templates",
        ] {
            assert_eq!(DropTag::from_tag(no.as_bytes()), None, "{no}");
        }
    }
}
