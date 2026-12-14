//! Content Security Policy: the part a page's inline scripts are held to.
//!
//! A `Content-Security-Policy` header is a list of policies, each a list of directives (`name source source ...`). An
//! inline `<script>` is governed by the first of `script-src-elem`, `script-src`, `default-src` that the policy has; an
//! inline event handler by `script-src-attr`, `script-src`, `default-src`. A policy that names none of them allows the
//! script. Hash sources (`'sha256-...'`, `'sha384-...'`, `'sha512-...'`) are verified against the inline script body's
//! SHA-2 digest (standard or URL-safe base64); attribute handlers do not honour `'unsafe-hashes'`.

#[derive(Clone, Debug, PartialEq)]
pub struct Policy {
    pub raw: String,
    directives: Vec<(String, Vec<String>)>,
}

/// A script a policy refused.
#[derive(Clone, Debug, PartialEq)]
pub struct Violation {
    /// The directive that refused it, as the browser reports it (`script-src-elem`).
    pub directive: String,
    /// The policy text.
    pub policy: String,
    /// `inline` for an `<script>` body or event handler attribute.
    pub blocked: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Element,
    Attribute,
}

/// What an inline script is checked against: its nonce, and its body for the hash sources.
pub struct Inline<'a> {
    pub nonce: Option<&'a str>,
    pub body: &'a str,
}

fn b64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// `'sha256-…'` sources match when the body's digest (standard or URL-safe base64) is the one named.
fn hash_matches(sources: &[String], body: &str) -> bool {
    use sha2::{Digest, Sha256, Sha384, Sha512};
    let digests = [
        ("'sha256-", b64(&Sha256::digest(body.as_bytes()))),
        ("'sha384-", b64(&Sha384::digest(body.as_bytes()))),
        ("'sha512-", b64(&Sha512::digest(body.as_bytes()))),
    ];
    sources.iter().any(|s| {
        let l = s.to_ascii_lowercase();
        digests.iter().any(|(prefix, d)| {
            l.starts_with(prefix)
                && s[prefix.len()..]
                    .strip_suffix('\'')
                    .is_some_and(|want| want.replace('-', "+").replace('_', "/") == *d)
        })
    })
}

/// `(scheme, host, port)` of an absolute URL; the port is the scheme's default when absent.
fn origin_parts(url: &str) -> Option<(String, String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => {
            (h, p.parse().ok()?)
        }
        _ => (
            authority,
            if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("wss") {
                443
            } else {
                80
            },
        ),
    };
    Some((
        scheme.to_ascii_lowercase(),
        host.trim_matches(['[', ']']).to_ascii_lowercase(),
        port,
    ))
}

/// Does the source expression `src` allow loading `url` from a page at `page_url`?
fn source_allows(src: &str, url: &str, page_url: &str) -> bool {
    let l = src.to_ascii_lowercase();
    let Some((scheme, host, port)) = origin_parts(url) else {
        // data:, blob:, … : only a source naming the scheme allows them
        return url
            .split_once(':')
            .is_some_and(|(s, _)| l == format!("{}:", s.to_ascii_lowercase()));
    };
    match l.as_str() {
        "*" => return matches!(scheme.as_str(), "http" | "https" | "ws" | "wss"),
        "'self'" => {
            return origin_parts(page_url)
                .is_some_and(|(s, h, p)| s == scheme && h == host && p == port)
        }
        _ => {}
    }
    if l.starts_with('\'') {
        return false;
    }
    if let Some(only) = l.strip_suffix(':') {
        // a scheme source; `http:` also admits `https:` (an upgrade)
        return only == scheme
            || (only == "http" && scheme == "https")
            || (only == "ws" && scheme == "wss");
    }
    // host source: [scheme://]host[:port][/path]
    let (want_scheme, rest) = match l.split_once("://") {
        Some((s, r)) => (Some(s), r),
        None => (None, l.as_str()),
    };
    if let Some(ws) = want_scheme {
        if ws != scheme && !(ws == "http" && scheme == "https") {
            return false;
        }
    } else if let Some((ps, _, _)) = origin_parts(page_url) {
        // without a scheme the page's own scheme (or an upgrade of it) is required
        if ps != scheme && !(ps == "http" && scheme == "https") {
            return false;
        }
    }
    let authority_and_path = rest;
    let authority = authority_and_path.split(['/', '?']).next().unwrap_or("");
    let path = authority_and_path[authority.len()..]
        .split(['?', '#'])
        .next()
        .unwrap_or("");
    let (want_host, want_port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    let host_ok = match want_host.strip_prefix("*.") {
        Some(suffix) => host.ends_with(&format!(".{suffix}")),
        None => want_host == host,
    };
    let port_ok = match want_port {
        Some("*") => true,
        Some(p) => p.parse::<u16>().ok() == Some(port),
        None => port == if scheme == "https" { 443 } else { 80 },
    };
    let url_path = url
        .split_once("://")
        .map_or("", |(_, r)| &r[r.find('/').unwrap_or(r.len())..])
        .split(['?', '#'])
        .next()
        .unwrap_or("");
    let path_ok =
        path.is_empty() || (path.ends_with('/') && url_path.starts_with(path)) || url_path == path;
    host_ok && port_ok && path_ok
}

impl Policy {
    /// The policies of a header value (`a; b, c; d` is two policies).
    pub fn parse_header(value: &str) -> Vec<Policy> {
        value
            .split(',')
            .filter(|p| !p.trim().is_empty())
            .map(Policy::parse)
            .collect()
    }

    pub fn parse(text: &str) -> Policy {
        let mut directives: Vec<(String, Vec<String>)> = Vec::new();
        for d in text.split(';') {
            let mut parts = d.split_whitespace();
            let Some(name) = parts.next() else { continue };
            let name = name.to_ascii_lowercase();
            // the first occurrence of a directive wins
            if directives.iter().any(|(n, _)| *n == name) {
                continue;
            }
            directives.push((name, parts.map(str::to_string).collect()));
        }
        Policy {
            raw: text.trim().to_string(),
            directives,
        }
    }

    fn directive(&self, name: &str) -> Option<&[String]> {
        self.directives
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, s)| s.as_slice())
    }

    /// The directive that governs scripts of `kind`, with its name as a browser reports a violation of it.
    fn governing(&self, kind: Kind) -> Option<(&[String], &'static str)> {
        let (specific, name): (&str, &'static str) = match kind {
            Kind::Element => ("script-src-elem", "script-src-elem"),
            Kind::Attribute => ("script-src-attr", "script-src-attr"),
        };
        self.directive(specific)
            .or_else(|| self.directive("script-src"))
            .or_else(|| self.directive("default-src"))
            .map(|s| (s, name))
    }

    /// `Some(violated directive)` if this policy refuses an inline script of `kind`.
    pub fn refuses_inline(&self, kind: Kind, inline: &Inline<'_>) -> Option<&'static str> {
        let (sources, name) = self.governing(kind)?;
        let has = |f: &dyn Fn(&str) -> bool| sources.iter().any(|s| f(s));
        if sources.iter().all(|s| s.eq_ignore_ascii_case("'none'")) {
            return Some(name);
        }
        let nonce_sources = has(&|s| s.to_ascii_lowercase().starts_with("'nonce-"));
        let hash_sources = has(&|s| s.to_ascii_lowercase().starts_with("'sha"));
        if kind == Kind::Element {
            if let Some(n) = inline.nonce {
                if sources.iter().any(|s| {
                    s.strip_prefix("'nonce-").and_then(|r| r.strip_suffix('\'')) == Some(n)
                }) {
                    return None;
                }
            }
            if hash_sources && hash_matches(sources, inline.body) {
                return None;
            }
        }
        // `'unsafe-inline'` is ignored once the policy names a nonce or a hash
        if !nonce_sources && !hash_sources && has(&|s| s.eq_ignore_ascii_case("'unsafe-inline'")) {
            return None;
        }
        Some(name)
    }

    /// `Some(violated directive)` if this policy refuses to load the stylesheet at `url` into a page at `page_url`.
    pub fn refuses_style(&self, url: &str, page_url: &str) -> Option<&'static str> {
        let sources = self
            .directive("style-src-elem")
            .or_else(|| self.directive("style-src"))
            .or_else(|| self.directive("default-src"))?;
        let name = "style-src-elem";
        if sources.iter().all(|s| s.eq_ignore_ascii_case("'none'")) {
            return Some(name);
        }
        if sources.iter().any(|s| source_allows(s, url, page_url)) {
            None
        } else {
            Some(name)
        }
    }

    /// `Some(violated directive)` if this policy refuses to load the script at `url` into a page at `page_url`.
    pub fn refuses_external(
        &self,
        url: &str,
        page_url: &str,
        nonce: Option<&str>,
    ) -> Option<&'static str> {
        let (sources, name) = self.governing(Kind::Element)?;
        if sources.iter().all(|s| s.eq_ignore_ascii_case("'none'")) {
            return Some(name);
        }
        let nonce_ok = nonce.is_some_and(|n| {
            sources
                .iter()
                .any(|s| s.strip_prefix("'nonce-").and_then(|r| r.strip_suffix('\'')) == Some(n))
        });
        if nonce_ok {
            return None;
        }
        // `'strict-dynamic'` trusts what a nonce or hash trusted, and ignores host lists
        if sources
            .iter()
            .any(|s| s.eq_ignore_ascii_case("'strict-dynamic'"))
        {
            return Some(name);
        }
        if sources.iter().any(|s| source_allows(s, url, page_url)) {
            None
        } else {
            Some(name)
        }
    }
}

/// The first violation among `policies` for an inline script.
pub fn check_inline(policies: &[Policy], kind: Kind, inline: &Inline<'_>) -> Option<Violation> {
    policies.iter().find_map(|p| {
        p.refuses_inline(kind, inline).map(|d| Violation {
            directive: d.to_string(),
            policy: p.raw.clone(),
            blocked: "inline".to_string(),
        })
    })
}

/// The first violation among `policies` for loading the stylesheet at `url`.
pub fn check_style(policies: &[Policy], url: &str, page_url: &str) -> Option<Violation> {
    policies.iter().find_map(|p| {
        p.refuses_style(url, page_url).map(|d| Violation {
            directive: d.to_string(),
            policy: p.raw.clone(),
            blocked: url.to_string(),
        })
    })
}

/// The first violation among `policies` for loading the script at `url`.
pub fn check_external(
    policies: &[Policy],
    url: &str,
    page_url: &str,
    nonce: Option<&str>,
) -> Option<Violation> {
    policies.iter().find_map(|p| {
        p.refuses_external(url, page_url, nonce).map(|d| Violation {
            directive: d.to_string(),
            policy: p.raw.clone(),
            blocked: url.to_string(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inline(header: &str, kind: Kind, nonce: Option<&str>, body: &str) -> bool {
        check_inline(&Policy::parse_header(header), kind, &Inline { nonce, body }).is_some()
    }

    fn refused(header: &str, kind: Kind, nonce: Option<&str>) -> bool {
        inline(header, kind, nonce, "x")
    }

    fn external(header: &str, url: &str) -> bool {
        check_external(
            &Policy::parse_header(header),
            url,
            "https://app.test/page",
            None,
        )
        .is_some()
    }

    fn style_refused(header: &str, url: &str) -> bool {
        check_style(&Policy::parse_header(header), url, "https://app.test/page").is_some()
    }

    #[test]
    fn style_src_governs_a_stylesheet() {
        assert!(style_refused("style-src 'none'", "https://cdn.test/a.css"));
        assert!(!style_refused("style-src 'self'", "https://app.test/a.css"));
        assert!(style_refused("style-src 'self'", "https://cdn.test/a.css"));
        assert!(style_refused(
            "default-src 'none'",
            "https://cdn.test/a.css"
        ));
        // Negative control: a policy with no style or default directive allows it.
        assert!(!style_refused("img-src 'self'", "https://cdn.test/a.css"));
    }

    #[test]
    fn none_refuses_every_inline_script() {
        assert!(refused("script-src 'none'", Kind::Element, None));
        assert!(refused("script-src 'none'", Kind::Element, Some("x")));
    }

    #[test]
    fn a_policy_without_script_directives_allows() {
        assert!(!refused("img-src 'self'", Kind::Element, None));
        assert!(!refused("", Kind::Element, None));
    }

    #[test]
    fn nonce_must_match() {
        assert!(refused("script-src 'nonce-abc'", Kind::Element, None));
        assert!(refused(
            "script-src 'nonce-abc'",
            Kind::Element,
            Some("zzz")
        ));
        assert!(!refused(
            "script-src 'nonce-abc'",
            Kind::Element,
            Some("abc")
        ));
    }

    #[test]
    fn unsafe_inline_is_ignored_beside_a_nonce_or_hash() {
        assert!(!refused("script-src 'unsafe-inline'", Kind::Element, None));
        assert!(refused(
            "script-src 'unsafe-inline' 'nonce-abc'",
            Kind::Element,
            None
        ));
        assert!(refused(
            "script-src 'unsafe-inline' 'sha256-AAAA'",
            Kind::Element,
            None
        ));
    }

    #[test]
    fn a_hash_source_matches_only_the_script_it_names() {
        // sha256("alert(1)") in base64
        let h = "script-src 'sha256-bhHHL3z2vDgxUt0W3dWQOrprscmda2Y5pLsLg4GF+pI='";
        assert!(!inline(h, Kind::Element, None, "alert(1)"));
        assert!(inline(h, Kind::Element, None, "alert(2)"));
        // handlers are not covered by a hash
        assert!(inline(h, Kind::Attribute, None, "alert(1)"));
    }

    #[test]
    fn default_src_covers_scripts_and_handlers() {
        assert!(refused("default-src 'self'", Kind::Element, None));
        assert!(refused("default-src 'self'", Kind::Attribute, None));
        assert!(!refused(
            "default-src 'self'; script-src 'unsafe-inline'",
            Kind::Element,
            None
        ));
    }

    #[test]
    fn every_policy_of_a_header_must_allow() {
        assert!(refused(
            "script-src 'unsafe-inline', script-src 'none'",
            Kind::Element,
            None
        ));
    }

    #[test]
    fn element_and_attribute_directives_are_separate() {
        assert!(!refused(
            "script-src-elem 'self'; script-src-attr 'unsafe-inline'",
            Kind::Attribute,
            None
        ));
        assert!(refused(
            "script-src-elem 'self'; script-src-attr 'unsafe-inline'",
            Kind::Element,
            None
        ));
    }

    #[test]
    fn self_allows_the_pages_own_origin_only() {
        assert!(!external("script-src 'self'", "https://app.test/a.js"));
        assert!(external("script-src 'self'", "https://cdn.test/a.js"));
        assert!(external("script-src 'self'", "http://app.test/a.js"));
        assert!(external("script-src 'self'", "https://app.test:8443/a.js"));
    }

    #[test]
    fn host_sources_match_hosts_wildcards_ports_and_paths() {
        assert!(!external("script-src cdn.test", "https://cdn.test/a.js"));
        assert!(external("script-src cdn.test", "https://other.test/a.js"));
        assert!(!external(
            "script-src *.cdn.test",
            "https://x.cdn.test/a.js"
        ));
        assert!(external("script-src *.cdn.test", "https://cdn.test/a.js"));
        assert!(!external(
            "script-src https://cdn.test:8443",
            "https://cdn.test:8443/a.js"
        ));
        assert!(external(
            "script-src https://cdn.test",
            "https://cdn.test:8443/a.js"
        ));
        assert!(!external(
            "script-src cdn.test/lib/",
            "https://cdn.test/lib/a.js"
        ));
        assert!(external(
            "script-src cdn.test/lib/",
            "https://cdn.test/other/a.js"
        ));
        assert!(!external(
            "script-src cdn.test/a.js",
            "https://cdn.test/a.js"
        ));
    }

    #[test]
    fn scheme_and_wildcard_sources() {
        assert!(!external("script-src https:", "https://any.test/a.js"));
        assert!(external("script-src https:", "http://any.test/a.js"));
        assert!(!external("script-src *", "https://any.test/a.js"));
        assert!(external("script-src *", "data:text/javascript,1"));
        assert!(!external("script-src data:", "data:text/javascript,1"));
    }

    #[test]
    fn a_nonce_admits_an_external_script_and_strict_dynamic_ignores_hosts() {
        let p = Policy::parse_header("script-src 'nonce-abc' 'strict-dynamic' cdn.test");
        assert!(check_external(
            &p,
            "https://cdn.test/a.js",
            "https://app.test/",
            Some("abc")
        )
        .is_none());
        assert!(check_external(&p, "https://cdn.test/a.js", "https://app.test/", None).is_some());
    }
}
