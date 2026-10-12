//! Byte-level tag and attribute boundaries for the extraction scanner.

use super::eqi;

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
pub(super) fn is_void_tag(tag: &[u8]) -> bool {
    eqi(tag, b"area")
        || eqi(tag, b"base")
        || eqi(tag, b"br")
        || eqi(tag, b"col")
        || eqi(tag, b"embed")
        || eqi(tag, b"hr")
        || eqi(tag, b"img")
        || eqi(tag, b"input")
        || eqi(tag, b"link")
        || eqi(tag, b"meta")
        || eqi(tag, b"param")
        || eqi(tag, b"source")
        || eqi(tag, b"track")
        || eqi(tag, b"wbr")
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
