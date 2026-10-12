//! HTTP(S) reference resolution and HTML base selection for extraction.
//!
//! Explicit target schemes, fragments and protocol-relative targets retain the
//! public resolver's existing spelling. Relative paths remove literal dot
//! segments; percent-encoded segments stay opaque. This is not WHATWG URL
//! canonicalisation, network validation or an SSRF policy.

use super::super::attr_val;
use super::{has_attr_name, rawtext_end, tag_end};

struct HttpBase<'a> {
    origin: &'a str,
    path: &'a str,
    query: Option<&'a str>,
}

fn scheme(reference: &str) -> Option<&str> {
    let (name, _) = reference.split_once(':')?;
    (name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')))
    .then_some(name)
}

fn valid_port(port: &str) -> bool {
    !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
}

fn valid_host(host: &str) -> bool {
    if host.is_empty() || host.chars().any(char::is_whitespace) {
        return false;
    }
    let bytes = host.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if !bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
                || !bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit)
            {
                return false;
            }
            i += 3;
        } else if bytes[i] >= 128
            || bytes[i].is_ascii_alphanumeric()
            || b"-._~!$&'()*+,;=".contains(&bytes[i])
        {
            // Non-ASCII host spelling is preserved; IDNA is outside this helper.
            i += 1;
        } else {
            return false;
        }
    }
    true
}

fn http_base(base: &str) -> Option<HttpBase<'_>> {
    let name = scheme(base)?;
    if !name.eq_ignore_ascii_case("http") && !name.eq_ignore_ascii_case("https") {
        return None;
    }
    if base.bytes().any(|b| {
        b.is_ascii_control() || b.is_ascii_whitespace() || matches!(b, b'<' | b'>' | b'"' | b'\\')
    }) {
        return None;
    }
    let start = name.len() + 3;
    if !base[name.len()..].starts_with("://") {
        return None;
    }
    let authority_end = base[start..]
        .find(['/', '?', '#'])
        .map_or(base.len(), |p| start + p);
    let authority = &base[start..authority_end];
    let host_port = authority.rsplit('@').next()?;
    if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        host_port[1..end].parse::<std::net::Ipv6Addr>().ok()?;
        let suffix = &host_port[end + 1..];
        if !suffix.is_empty() && !valid_port(suffix.strip_prefix(':')?) {
            return None;
        }
    } else {
        let (host, port) = host_port
            .split_once(':')
            .map_or((host_port, None), |(h, p)| (h, Some(p)));
        if !valid_host(host) {
            return None;
        }
        if port.is_some_and(|port| !valid_port(port)) {
            return None;
        }
    }
    let remainder = base[authority_end..].split('#').next().unwrap_or("");
    let (path, query) = remainder
        .split_once('?')
        .map_or((remainder, None), |(p, q)| (p, Some(q)));
    Some(HttpBase {
        origin: &base[..authority_end],
        path,
        query,
    })
}

fn remove_dot_segments(path: &str) -> String {
    // Joined HTTP paths are rooted. The stack stores source slices, preserving
    // empty internal segments and never treating percent-encoded dots as dots.
    let mut segments = Vec::new();
    for segment in path.split('/') {
        match segment {
            "." => {}
            ".." => {
                if segments.len() > 1 {
                    segments.pop();
                }
            }
            _ => segments.push(segment),
        }
    }
    if path.ends_with("/.") || path.ends_with("/..") {
        segments.push("");
    }
    segments.join("/")
}

fn join_http(base: &str, reference: &str) -> Option<String> {
    let base = http_base(base)?;
    let (without_fragment, fragment) = reference
        .split_once('#')
        .map_or((reference, None), |(p, f)| (p, Some(f)));
    let (path, query) = without_fragment
        .split_once('?')
        .map_or((without_fragment, None), |(p, q)| (p, Some(q)));
    let merged = if path.is_empty() {
        base.path.to_string()
    } else if path.starts_with('/') {
        remove_dot_segments(path)
    } else {
        let directory = base.path.rfind('/').map_or("/", |p| &base.path[..=p]);
        remove_dot_segments(&format!("{directory}{path}"))
    };
    let query = if path.is_empty() {
        query.or(base.query)
    } else {
        query
    };
    let mut output = format!("{}{merged}", base.origin);
    if let Some(query) = query {
        output.push('?');
        output.push_str(query);
    }
    if let Some(fragment) = fragment {
        output.push('#');
        output.push_str(fragment);
    }
    Some(output)
}

fn join_file(base: &str, reference: &str) -> Option<String> {
    let base_path = base.strip_prefix("file://")?;
    if !base_path.starts_with('/') {
        return None;
    }
    let (without_fragment, fragment) = reference
        .split_once('#')
        .map_or((reference, None), |(path, suffix)| (path, Some(suffix)));
    let (path, query) = without_fragment
        .split_once('?')
        .map_or((without_fragment, None), |(path, suffix)| {
            (path, Some(suffix))
        });
    let base_path = base_path.split(['?', '#']).next().unwrap_or(base_path);
    let merged = if path.is_empty() {
        base_path.to_string()
    } else if path.starts_with('/') {
        remove_dot_segments(path)
    } else {
        let directory = base_path
            .rfind('/')
            .map_or("/", |index| &base_path[..=index]);
        remove_dot_segments(&format!("{directory}{path}"))
    };
    let mut output = format!("file://{merged}");
    if let Some(query) = query {
        output.push('?');
        output.push_str(query);
    }
    if let Some(fragment) = fragment {
        output.push('#');
        output.push_str(fragment);
    }
    Some(output)
}

/// Resolve relative HTTP paths; preserve the existing direct-target contract.
/// An unsupported/malformed page base leaves the trimmed reference unchanged.
pub(crate) fn resolve_url(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.is_empty() || href.starts_with('#') || href.starts_with("//") || scheme(href).is_some()
    {
        return href.to_string();
    }
    join_http(base, href)
        .or_else(|| join_file(base, href))
        .unwrap_or_else(|| href.to_string())
}

fn declared_base(page_url: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() {
        return Some(page_url.to_string());
    }
    let resolved = if href.starts_with("//") {
        let name = scheme(page_url)?;
        format!("{name}:{href}")
    } else if scheme(href).is_some() {
        href.to_string()
    } else {
        join_http(page_url, href)?
    };
    // HTTP(S) is the admitted base domain. Other explicit target schemes still
    // pass through resolve_url unchanged, but cannot become a traversal base.
    let parsed = http_base(&resolved)?;
    let suffix = &resolved[parsed.origin.len() + parsed.path.len()..];
    Some(format!(
        "{}{}{suffix}",
        parsed.origin,
        remove_dot_segments(parsed.path)
    ))
}

/// The first real base element with href governs, including an empty or invalid
/// href. Those values fall back to page_url; later base elements do not replace
/// them. Comment, attribute, raw-text and template contents cannot supply bases.
pub(crate) fn effective_base(html: &str, page_url: &str) -> String {
    // Every admitted ASCII base start contains one of these prefixes. A
    // possible match retains the full lexical authority checks below.
    if !memchr::memchr_iter(b'<', html.as_bytes()).any(|at| {
        html.as_bytes()[at + 1..]
            .get(..2)
            .is_some_and(|pre| pre.eq_ignore_ascii_case(b"ba"))
    }) {
        return page_url.to_string();
    }
    let bytes = html.as_bytes();
    let mut i = 0;
    let mut template_depth = 0usize;
    while let Some(offset) = bytes[i..].iter().position(|&b| b == b'<') {
        i += offset;
        if bytes[i..].starts_with(b"<!--") {
            let Some(end) = bytes[i + 4..].windows(3).position(|w| w == b"-->") else {
                break;
            };
            i += 4 + end + 3;
            continue;
        }
        if bytes[i..].starts_with(b"<![CDATA[") {
            let Some(end) = bytes[i + 9..].windows(3).position(|w| w == b"]]>") else {
                break;
            };
            i += 9 + end + 3;
            continue;
        }
        let closing = bytes.get(i + 1) == Some(&b'/');
        let start = i + if closing { 2 } else { 1 };
        if !closing
            && !bytes.get(start).is_some_and(u8::is_ascii_alphabetic)
            && !matches!(bytes.get(start), Some(b'!' | b'?'))
        {
            // A stray '<' is text. A later '<base>' can still be a real token.
            i += 1;
            continue;
        }
        let mut name_end = start;
        while bytes.get(name_end).is_some_and(u8::is_ascii_alphanumeric) {
            name_end += 1;
        }
        let name = &bytes[start..name_end];
        if name.is_empty()
            || bytes
                .get(name_end)
                .is_some_and(|b| !b.is_ascii_whitespace() && !matches!(b, b'/' | b'>'))
        {
            // A malformed tag still owns its quoted attribute region.
            let Some(end) = tag_end(bytes, name_end) else {
                break;
            };
            i = end + 1;
            continue;
        }
        let Some(end) = tag_end(bytes, name_end) else {
            break;
        };
        let attrs = &bytes[name_end..end];
        i = end + 1;
        if name.eq_ignore_ascii_case(b"template") {
            if closing {
                template_depth = template_depth.saturating_sub(1);
            } else {
                template_depth = template_depth.saturating_add(1);
            }
        }
        if closing {
            continue;
        }
        if name.eq_ignore_ascii_case(b"plaintext") {
            break;
        }
        let raw_name = [
            b"script".as_slice(),
            b"style",
            b"textarea",
            b"title",
            b"xmp",
            b"iframe",
            b"noembed",
            b"noframes",
        ]
        .into_iter()
        .find(|raw| name.eq_ignore_ascii_case(raw));
        if let Some(raw) = raw_name {
            let mut close = Vec::with_capacity(raw.len() + 2);
            close.extend_from_slice(b"</");
            close.extend_from_slice(raw);
            i = rawtext_end(bytes, i, &close).unwrap_or(bytes.len());
            continue;
        }
        if template_depth == 0
            && name.eq_ignore_ascii_case(b"base")
            && has_attr_name(attrs, b"href")
        {
            return declared_base(page_url, &attr_val(attrs, b"href"))
                .unwrap_or_else(|| page_url.to_string());
        }
    }
    page_url.to_string()
}

#[cfg(test)]
mod base_prefix_review {
    use super::{effective_base, resolve_url};

    #[test]
    fn all_ascii_base_name_cases_keep_authority() {
        for mask in 0..16 {
            let name: String = b"base"
                .iter()
                .enumerate()
                .map(|(i, byte)| {
                    char::from(if mask & (1 << i) == 0 {
                        *byte
                    } else {
                        byte.to_ascii_uppercase()
                    })
                })
                .collect();
            let html = format!("<{name} href='/assets/'>");
            assert_eq!(
                effective_base(&html, "https://example.test/page"),
                "https://example.test/assets/",
                "mask {mask}"
            );
        }
    }

    #[test]
    fn prefix_candidates_still_require_a_real_base() {
        for html in [
            "<p>Text</p>",
            "<banana href='/wrong/'>",
            "<!-- <base href='/wrong/'> -->",
            "<script>'<base href=/wrong/>'</script>",
            "<template><base href='/wrong/'></template>",
            "<p title=\"<base href='/wrong/'>\">Text</p>",
        ] {
            assert_eq!(
                effective_base(html, "https://example.test/page"),
                "https://example.test/page"
            );
        }
    }

    #[test]
    fn file_base_resolves_relative_fixture_links_without_http_rewriting() {
        let base = "file:///tmp/site/dir/index.html";
        assert_eq!(
            resolve_url(base, "page.html"),
            "file:///tmp/site/dir/page.html"
        );
        assert_eq!(
            resolve_url(base, "../page.html"),
            "file:///tmp/site/page.html"
        );
        assert_eq!(
            resolve_url(base, "/root/page.html"),
            "file:///root/page.html"
        );
        assert_eq!(
            resolve_url(base, "https://example.test/page"),
            "https://example.test/page"
        );
    }
}
