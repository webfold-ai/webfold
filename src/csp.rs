//! Content Security Policy: the part a page's inline scripts are held to.
//!
//! A `Content-Security-Policy` header is a list of policies, each a list of directives (`name source source ...`). An
//! inline `<script>` is governed by the first of `script-src-elem`, `script-src`, `default-src` that the policy has; an
//! inline event handler by `script-src-attr`, `script-src`, `default-src`. A policy that names none of them allows the
//! script. Hash sources (`'sha256-...'`) are taken as matching: the hash is not computed.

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

impl Policy {
    /// The policies of a header value (`a; b, c; d` is two policies).
    pub fn parse_header(value: &str) -> Vec<Policy> {
        value.split(',').filter(|p| !p.trim().is_empty()).map(Policy::parse).collect()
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
        Policy { raw: text.trim().to_string(), directives }
    }

    fn directive(&self, name: &str) -> Option<&[String]> {
        self.directives.iter().find(|(n, _)| n == name).map(|(_, s)| s.as_slice())
    }

    /// `Some(violated directive)` if this policy refuses an inline script of `kind` carrying `nonce`.
    pub fn refuses_inline(&self, kind: Kind, nonce: Option<&str>) -> Option<&'static str> {
        let (specific, name): (&str, &'static str) = match kind {
            Kind::Element => ("script-src-elem", "script-src-elem"),
            Kind::Attribute => ("script-src-attr", "script-src-attr"),
        };
        let sources = self.directive(specific).or_else(|| self.directive("script-src")).or_else(|| self.directive("default-src"))?;
        let has = |f: &dyn Fn(&str) -> bool| sources.iter().any(|s| f(s));
        if sources.iter().all(|s| s.eq_ignore_ascii_case("'none'")) {
            return Some(name);
        }
        let nonce_sources = has(&|s| s.to_ascii_lowercase().starts_with("'nonce-"));
        let hash_sources = has(&|s| {
            let l = s.to_ascii_lowercase();
            l.starts_with("'sha256-") || l.starts_with("'sha384-") || l.starts_with("'sha512-")
        });
        if kind == Kind::Element {
            if let Some(n) = nonce {
                if sources.iter().any(|s| s.strip_prefix("'nonce-").and_then(|r| r.strip_suffix('\'')) == Some(n)) {
                    return None;
                }
            }
        }
        // a hash cannot be checked here: the script is given the benefit of the doubt
        if hash_sources {
            return None;
        }
        // `'unsafe-inline'` is ignored once the policy names a nonce
        if !nonce_sources && has(&|s| s.eq_ignore_ascii_case("'unsafe-inline'")) {
            return None;
        }
        Some(name)
    }
}

/// The first violation among `policies` for an inline script.
pub fn check_inline(policies: &[Policy], kind: Kind, nonce: Option<&str>) -> Option<Violation> {
    policies.iter().find_map(|p| {
        p.refuses_inline(kind, nonce).map(|d| Violation { directive: d.to_string(), policy: p.raw.clone(), blocked: "inline".to_string() })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(header: &str, kind: Kind, nonce: Option<&str>) -> bool {
        check_inline(&Policy::parse_header(header), kind, nonce).is_some()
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
        assert!(refused("script-src 'nonce-abc'", Kind::Element, Some("zzz")));
        assert!(!refused("script-src 'nonce-abc'", Kind::Element, Some("abc")));
    }

    #[test]
    fn unsafe_inline_is_ignored_beside_a_nonce() {
        assert!(!refused("script-src 'unsafe-inline'", Kind::Element, None));
        assert!(refused("script-src 'unsafe-inline' 'nonce-abc'", Kind::Element, None));
    }

    #[test]
    fn default_src_covers_scripts_and_handlers() {
        assert!(refused("default-src 'self'", Kind::Element, None));
        assert!(refused("default-src 'self'", Kind::Attribute, None));
        assert!(!refused("default-src 'self'; script-src 'unsafe-inline'", Kind::Element, None));
    }

    #[test]
    fn every_policy_of_a_header_must_allow() {
        assert!(refused("script-src 'unsafe-inline', script-src 'none'", Kind::Element, None));
    }

    #[test]
    fn element_and_attribute_directives_are_separate() {
        assert!(!refused("script-src-elem 'self'; script-src-attr 'unsafe-inline'", Kind::Attribute, None));
        assert!(refused("script-src-elem 'self'; script-src-attr 'unsafe-inline'", Kind::Element, None));
    }
}
