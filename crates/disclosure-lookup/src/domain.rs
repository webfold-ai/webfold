//! Input normalisation and the registered domain: what may leave the machine.
//!
//! The registered domain is computed against the Public Suffix List (`psl`, ICANN and private
//! sections alike, so `alice.github.io` is a domain of its own and `github.io` is a bare suffix).
//! A name under no listed suffix, an IP literal, a single label and a reserved-use suffix all
//! yield `None`, and `None` is never sent.

/// The host an input line names: a bare domain, `host:port`, or a full URL (scheme, userinfo,
/// path, query and fragment dropped), lowercased, without its trailing dot. `None` when nothing
/// that could be a host is left.
pub fn host_of(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    // A URL scheme: letters, then letters, digits, `+`, `.` or `-`, then `://`.
    let rest = s
        .find("://")
        .filter(|&i| i > 0 && is_scheme(&s[..i]))
        .map_or(s, |i| &s[i + 3..]);
    // A protocol-relative reference: `//host/path`.
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    // The authority ends at the first path, query or fragment character.
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // Userinfo ends at the last `@`.
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if let Some(after) = host_port.strip_prefix('[') {
        // A bracketed IPv6 literal, with or without a port.
        after.split(']').next().unwrap_or(after)
    } else {
        match host_port.rsplit_once(':') {
            // `host:port`, the port being all digits; a bare trailing colon is nothing.
            Some((h, p)) if p.is_empty() || p.bytes().all(|b| b.is_ascii_digit()) => h,
            _ => host_port,
        }
    };
    let host = host.trim_end_matches('.').to_lowercase();
    (!host.is_empty()).then_some(host)
}

fn is_scheme(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

/// The registered domain to look up for a host, or `None` when nothing public may be sent:
/// an IP address, a single label, a bare public suffix (`co.uk`), a reserved-use name
/// (`printer.local`, `router.home.arpa`) or a name whose suffix is not on the list
/// (`vpn.corp.internal`).
pub fn registered_domain(host: &str) -> Option<String> {
    let host = host.trim().trim_end_matches('.').to_lowercase();
    if host.is_empty() || !host.contains('.') || !is_host_shape(&host) || is_ip_literal(&host) {
        return None;
    }
    let domain = psl::domain(host.as_bytes())?;
    // The list's default rule makes an unlisted TLD its own suffix; only a listed suffix
    // (ICANN or private) is public.
    if !domain.suffix().is_known() || is_reserved(&host) {
        return None;
    }
    let domain = std::str::from_utf8(domain.as_bytes()).ok()?;
    (!domain.is_empty()).then(|| domain.to_string())
}

/// Letters, digits, a hyphen or a dot, and no label empty at the ends: the shape of a host name
/// as the list reads it. Internationalised names are accepted in their Unicode form, as the
/// list holds them.
fn is_host_shape(host: &str) -> bool {
    host.chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '.'))
        && host
            .split('.')
            .all(|l| !l.is_empty() && !l.starts_with('-') && !l.ends_with('-'))
}

/// An IPv4 address in dotted notation (four all-numeric labels), or anything with a colon
/// (an IPv6 literal, bracketed or not).
fn is_ip_literal(host: &str) -> bool {
    if host.contains(':') {
        return true;
    }
    let labels: Vec<&str> = host.split('.').collect();
    labels.len() == 4
        && labels
            .iter()
            .all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_digit()))
}

/// Reserved and special-use suffixes (RFC 6762, RFC 6761, RFC 8375 and the usual internal
/// ones): never a public name, whatever the list knows of them.
fn is_reserved(host: &str) -> bool {
    const TOP: [&str; 12] = [
        "localhost",
        "local",
        "internal",
        "intranet",
        "corp",
        "home",
        "lan",
        "private",
        "test",
        "invalid",
        "example",
        "onion",
    ];
    let last = host.rsplit('.').next().unwrap_or_default();
    TOP.contains(&last) || host.ends_with(".home.arpa")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subdomains_collapse_to_the_registered_domain() {
        assert_eq!(
            registered_domain("github.com").as_deref(),
            Some("github.com")
        );
        assert_eq!(
            registered_domain("www.github.com").as_deref(),
            Some("github.com")
        );
        assert_eq!(
            registered_domain("vpn.example.co.uk").as_deref(),
            Some("example.co.uk")
        );
        assert_eq!(
            registered_domain("a.b.example.com.au").as_deref(),
            Some("example.com.au")
        );
    }

    #[test]
    fn shared_hosting_suffixes_are_their_own_domains() {
        // github.io is a private suffix: alice.github.io is a site, github.io is not.
        assert_eq!(
            registered_domain("alice.github.io").as_deref(),
            Some("alice.github.io")
        );
        assert_eq!(
            registered_domain("x.alice.github.io").as_deref(),
            Some("alice.github.io")
        );
        assert_eq!(
            registered_domain("foo.pages.dev").as_deref(),
            Some("foo.pages.dev")
        );
    }

    #[test]
    fn case_and_trailing_dots_are_normalised() {
        assert_eq!(
            registered_domain("WWW.Example.com.").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            registered_domain("  Example.COM  ").as_deref(),
            Some("example.com")
        );
    }

    #[test]
    fn nothing_private_is_ever_a_registered_domain() {
        for host in [
            "vpn.corp.internal",
            "printer.local",
            "intranet",
            "localhost",
            "router.home.arpa",
            "co.uk",
            "github.io",
            "com",
            "",
            ".",
            "10.0.0.1",
            "192.168.0.1",
            "2001:db8::1",
            "[::1]",
            "example.test",
            "service.onion",
            "bad host",
            "exa mple.com",
            "evil\u{1b}.com",
            "-leading.com",
            "trailing-.com",
        ] {
            assert_eq!(registered_domain(host), None, "{host:?} must not be sent");
        }
    }

    #[test]
    fn internationalised_names_follow_the_list() {
        assert_eq!(registered_domain("bücher.de").as_deref(), Some("bücher.de"));
        assert_eq!(
            registered_domain("www.xn--bcher-kva.de").as_deref(),
            Some("xn--bcher-kva.de")
        );
    }

    #[test]
    fn host_of_tolerates_urls_ports_and_whitespace() {
        let cases = [
            ("example.com", "example.com"),
            ("  EXAMPLE.com.  ", "example.com"),
            ("https://example.com/about?x=1#top", "example.com"),
            ("http://www.example.com:8080/", "www.example.com"),
            ("example.com:443", "example.com"),
            ("https://user:pw@vpn.example.com/", "vpn.example.com"),
            ("mailto:security@example.com", "example.com"),
            ("HTTPS://EXAMPLE.COM", "example.com"),
            ("//cdn.example.com/lib.js", "cdn.example.com"),
            ("[2001:db8::1]:8443/x", "2001:db8::1"),
            ("[2001:db8::1]", "2001:db8::1"),
            ("192.168.0.1/24", "192.168.0.1"),
            ("alice.github.io", "alice.github.io"),
        ];
        for (input, want) in cases {
            assert_eq!(host_of(input).as_deref(), Some(want), "input {input:?}");
        }
        assert_eq!(host_of(""), None);
        assert_eq!(host_of("   "), None);
        assert_eq!(host_of("://"), None);
        assert_eq!(host_of("https://"), None);
        assert_eq!(host_of("example.com:"), Some("example.com".into()));
    }

    #[test]
    fn inputs_the_api_would_see_as_something_else_are_still_only_hosts() {
        // What is sent is always the registered domain of the host, never the line itself.
        assert_eq!(
            registered_domain(&host_of("https://vpn.example.co.uk/x").unwrap()).as_deref(),
            Some("example.co.uk")
        );
    }
}
