//! Crawled pages that were redirected while the crawl fetched them, plus the per-hop hygiene
//! of the redirect chains the link scan traced. A redirect loop, a redirect into an error, a
//! meta refresh on the final page and the chain length are not repeated here: they are
//! `LINK_REDIRECT_CHAIN` (a loop on a link), `LINK_BROKEN` / `REDIRECT_RESOURCE_BROKEN`,
//! `REDIRECT_META_REFRESH` and `LINK_REDIRECT_CHAIN` (at two hops).
//!
//! The chain checks read `probes.linkscan.chains` (one traced URL with its redirecting hops)
//! and judge what no other rule judges, as the source's `redirect_chain.py` does (a behavioral
//! port, see ATTRIBUTION.md): a hop that is the permanent kind of move (an http→https upgrade,
//! a www convergence, a trailing-slash-only change) answered with a temporary status, query
//! parameters a hop drops, and an https→http downgrade. `REDIRECT_TYPE` already judges the
//! same misuse on the start URL's own http, www and trailing-slash probes.

use crate::crawl_plan::{normalize, resolve};
use crate::seo::SignalSeverity;
use crate::seo_audit::{Finding, SiteInputs};

use super::push;

/// Chains reported per code in one audit. A site that redirects whole path families through
/// the same hop repeats the defect on every chain; the first chains name it.
const MAX_REPORTED: usize = 100;

pub(super) fn site_checks(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    for page in &inputs.pages {
        let Some(final_url) = page.final_url.as_deref() else {
            continue;
        };
        if normalize(final_url) == normalize(&page.url) {
            continue;
        }
        push(
            &mut out,
            "CRAWL_PAGE_REDIRECTED",
            SignalSeverity::Warn,
            false,
            Some(&page.url),
            format!(
                "{} redirects to {final_url}; link to the final address",
                page.url
            ),
        );
    }
    out.extend(chain_checks(inputs));
    out
}

/// Per-hop redirect-chain hygiene, over the chains the link scan traced.
fn chain_checks(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut reported = [0usize; 3];
    for chain in &inputs.probes.linkscan.chains {
        let mut temporary: Vec<String> = Vec::new();
        let mut lost: Vec<String> = Vec::new();
        let mut downgrade: Vec<String> = Vec::new();
        for hop in &chain.hops {
            if hop.kind != "http" {
                continue;
            }
            let Some(target) = hop
                .location
                .as_deref()
                .and_then(|loc| resolve(&hop.url, loc))
            else {
                continue;
            };
            // 308 keeps the method, as 301 does; 302, 303 and 307 are temporary.
            if !matches!(hop.status, 301 | 308) {
                if let Some(what) = looks_permanent(&hop.url, &target) {
                    temporary.push(format!(
                        "{} -> {target} ({what} answered with HTTP {}; use 301)",
                        hop.url, hop.status
                    ));
                }
            }
            let dropped = dropped_params(&hop.url, &target);
            if !dropped.is_empty() {
                lost.push(format!(
                    "{} -> {target} dropped {}",
                    hop.url,
                    dropped.join(", ")
                ));
            }
            if scheme(&hop.url) == "https" && scheme(&target) == "http" {
                downgrade.push(format!("{} -> {target}", hop.url));
            }
        }
        for (i, (code, items, lead)) in [
            (
                "REDIRECT_CHAIN_TEMPORARY",
                &temporary,
                "has a hop that moves the page for good but answers with a temporary status",
            ),
            (
                "REDIRECT_CHAIN_PARAM_LOST",
                &lost,
                "drops query parameters across a hop",
            ),
            (
                "REDIRECT_CHAIN_DOWNGRADE",
                &downgrade,
                "sends an https address to http",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if items.is_empty() || reported[i] >= MAX_REPORTED {
                continue;
            }
            reported[i] += 1;
            push(
                &mut out,
                code,
                SignalSeverity::Warn,
                false,
                Some(&chain.start),
                format!(
                    "Redirect chain from {} {lead}: {}",
                    chain.start,
                    join_sample(items)
                ),
            );
        }
    }
    out
}

/// Whether a hop is the permanent kind of move: an http→https upgrade, a www convergence,
/// or a trailing-slash-only change. Returns the description, or `None` when the change looks
/// temporary or the URLs are unrelated.
fn looks_permanent(current: &str, target: &str) -> Option<&'static str> {
    let (a, b) = (split(current), split(target));
    if a.scheme == "http" && b.scheme == "https" {
        return Some("an http→https upgrade");
    }
    if a.host != b.host && strip_www(&a.host) == strip_www(&b.host) {
        return Some("a www convergence");
    }
    if a.host == b.host && a.path != b.path {
        let (a_path, b_path) = (a.path.trim_end_matches('/'), b.path.trim_end_matches('/'));
        if a_path == b_path && a.query == b.query {
            return Some("a trailing-slash change");
        }
    }
    None
}

fn strip_www(host: &str) -> &str {
    host.strip_prefix("www.").unwrap_or(host)
}

fn scheme(url: &str) -> String {
    url.split_once("://")
        .map(|(s, _)| s.to_ascii_lowercase())
        .unwrap_or_default()
}

/// The scheme, host, path and query of a URL, the host lower-cased.
fn split(url: &str) -> Url<'_> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let before_fragment = rest.split('#').next().unwrap_or(rest);
    let (before_query, query) = match before_fragment.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (before_fragment, None),
    };
    let (authority, path) = match before_query.find('/') {
        Some(i) => (&before_query[..i], &before_query[i..]),
        None => (before_query, "/"),
    };
    Url {
        scheme: scheme(url),
        host: authority.to_ascii_lowercase(),
        path: path.to_string(),
        query: query.unwrap_or(""),
    }
}

struct Url<'a> {
    scheme: String,
    host: String,
    path: String,
    query: &'a str,
}

/// `key=value` pairs of a URL's query string, decoded as a form reader decodes them (`%XX`
/// and `+` for a space), blank values kept.
fn query_pairs(url: &str) -> Vec<(String, String)> {
    let Some((_, query)) = url.split_once('?') else {
        return Vec::new();
    };
    let query = query.split('#').next().unwrap_or("");
    query
        .split('&')
        .filter(|kv| !kv.is_empty())
        .map(|kv| match kv.split_once('=') {
            Some((k, v)) => (form_decode(k), form_decode(v)),
            None => (form_decode(kv), String::new()),
        })
        .collect()
}

/// The parameters of `from` that `to` no longer carries.
fn dropped_params(from: &str, to: &str) -> Vec<String> {
    let params = query_pairs(from);
    if params.is_empty() {
        return Vec::new();
    }
    let next = query_pairs(to);
    params
        .iter()
        .filter(|kv| !next.contains(kv))
        .map(|(k, v)| format!("{k}={v}"))
        .collect()
}

/// Query-string decoding: `+` is a space and `%XX` is a byte. Malformed escapes are kept.
fn form_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(b) => {
                        out.push(b);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// At most three items, then a count of the rest.
fn join_sample(items: &[String]) -> String {
    if items.len() <= 3 {
        items.join("; ")
    } else {
        format!("{}; (+{} more)", items[..3].join("; "), items.len() - 3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_probe::linkscan::{Hop, LinkScanFacts, RedirectChain};
    use crate::seo_rules::Probes;

    fn hop(url: &str, status: u16, location: &str) -> Hop {
        Hop {
            url: url.to_string(),
            status,
            location: Some(location.to_string()),
            kind: "http",
        }
    }

    /// A chain as the tracer records it: the redirecting responses, without the final one.
    fn chain(start: &str, hops: Vec<Hop>) -> RedirectChain {
        RedirectChain {
            start: start.to_string(),
            hops,
            final_url: String::new(),
            final_status: 200,
            loop_detected: false,
            error: None,
        }
    }

    fn run(chains: Vec<RedirectChain>) -> Vec<Finding> {
        let inputs = SiteInputs {
            probes: Probes {
                linkscan: LinkScanFacts {
                    chains,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        chain_checks(&inputs)
    }

    fn only(chains: Vec<RedirectChain>, code: &str) -> Finding {
        let f = run(chains);
        let found = f.iter().find(|f| f.code == code).unwrap_or_else(|| {
            panic!(
                "{code} not emitted; got {:?}",
                f.iter().map(|f| f.code).collect::<Vec<_>>()
            )
        });
        found.clone()
    }

    // ── 301 vs 302: a permanent move on a temporary status ──────────────────────────────

    #[test]
    fn http_to_https_upgrade_on_a_302_warns() {
        let t = only(
            vec![chain(
                "http://ex.test/a",
                vec![hop("http://ex.test/a", 302, "https://ex.test/a")],
            )],
            "REDIRECT_CHAIN_TEMPORARY",
        );
        assert_eq!(t.severity, SignalSeverity::Warn);
        assert!(!t.penalized);
        assert_eq!(t.url.as_deref(), Some("http://ex.test/a"));
        assert!(t.message.contains("http→https upgrade"));
        assert!(t.message.contains("HTTP 302"));
        assert!(t.message.contains("use 301"));
    }

    #[test]
    fn www_convergence_and_trailing_slash_are_permanent_moves_too() {
        let f = run(vec![chain(
            "https://www.ex.test/a",
            vec![hop("https://www.ex.test/a", 307, "https://ex.test/a")],
        )]);
        assert!(
            f.iter()
                .any(|f| f.code == "REDIRECT_CHAIN_TEMPORARY"
                    && f.message.contains("www convergence"))
        );
        let f = run(vec![chain(
            "https://ex.test/a",
            vec![hop("https://ex.test/a", 303, "https://ex.test/a/")],
        )]);
        assert!(f
            .iter()
            .any(|f| f.code == "REDIRECT_CHAIN_TEMPORARY"
                && f.message.contains("trailing-slash change")));
    }

    #[test]
    fn a_permanent_status_and_a_real_temporary_move_are_silent() {
        // 301 and 308 are the permanent statuses
        for status in [301, 308] {
            let f = run(vec![chain(
                "http://ex.test/a",
                vec![hop("http://ex.test/a", status, "https://ex.test/a")],
            )]);
            assert!(
                f.is_empty(),
                "HTTP {status}: {:?}",
                f.iter().map(|f| f.code).collect::<Vec<_>>()
            );
        }
        // a 302 to an unrelated path is a genuine temporary redirect
        let f = run(vec![chain(
            "https://ex.test/summer",
            vec![hop(
                "https://ex.test/summer",
                302,
                "https://ex.test/summer-sale",
            )],
        )]);
        assert!(f.is_empty());
    }

    // ── Query parameters kept across the hop ────────────────────────────────────────────

    #[test]
    fn dropped_query_parameters_warn() {
        let l = only(
            vec![chain(
                "https://ex.test/a?utm_source=mail&id=7",
                vec![hop(
                    "https://ex.test/a?utm_source=mail&id=7",
                    301,
                    "https://ex.test/b?id=7",
                )],
            )],
            "REDIRECT_CHAIN_PARAM_LOST",
        );
        assert_eq!(l.severity, SignalSeverity::Warn);
        assert!(!l.penalized);
        assert!(l.message.contains("dropped utm_source=mail"));
        assert!(
            !l.message.contains("id=7,") && !l.message.ends_with("id=7"),
            "{}",
            l.message
        );
    }

    #[test]
    fn kept_parameters_in_any_order_and_encoding_are_silent() {
        for target in [
            "https://ex.test/b?id=7&x=1",
            "https://ex.test/b?x=1&id=7",
            // the value re-encoded on the way: %20 for +, and a key written the same
            "https://ex.test/b?q=hello+world&id=7",
        ] {
            let from = if target.contains("q=") {
                "https://ex.test/a?id=7&q=hello%20world"
            } else {
                "https://ex.test/a?id=7&x=1"
            };
            let f = run(vec![chain(from, vec![hop(from, 301, target)])]);
            assert!(
                f.is_empty(),
                "{target}: {:?}",
                f.iter().map(|f| f.code).collect::<Vec<_>>()
            );
        }
        // a blank value kept blank
        let f = run(vec![chain(
            "https://ex.test/a?tag=",
            vec![hop(
                "https://ex.test/a?tag=",
                301,
                "https://ex.test/b?tag=&x=1",
            )],
        )]);
        assert!(f.is_empty());
    }

    #[test]
    fn a_relative_location_is_resolved_before_comparing() {
        let l = only(
            vec![chain(
                "https://ex.test/a?x=1",
                vec![hop("https://ex.test/a?x=1", 301, "/b")],
            )],
            "REDIRECT_CHAIN_PARAM_LOST",
        );
        assert!(l
            .message
            .contains("https://ex.test/a?x=1 -> https://ex.test/b dropped x=1"));
    }

    // ── HTTPS → HTTP ────────────────────────────────────────────────────────────────────

    #[test]
    fn https_to_http_hop_warns() {
        let d = only(
            vec![chain(
                "https://ex.test/a",
                vec![hop("https://ex.test/a", 301, "http://cdn.test/a")],
            )],
            "REDIRECT_CHAIN_DOWNGRADE",
        );
        assert_eq!(d.severity, SignalSeverity::Warn);
        assert!(!d.penalized);
        assert!(d.message.contains("https://ex.test/a -> http://cdn.test/a"));
        // the http→https direction is the good one and stays silent
        let f = run(vec![chain(
            "http://ex.test/a",
            vec![hop("http://ex.test/a", 301, "https://ex.test/a")],
        )]);
        assert!(f.is_empty());
    }

    // ── What is not judged here ─────────────────────────────────────────────────────────

    #[test]
    fn client_redirect_hops_and_redirectless_chains_are_skipped() {
        // a meta-refresh hop carries no redirect status: the 301/302 logic does not apply
        let f = run(vec![chain(
            "https://ex.test/a",
            vec![Hop {
                url: "https://ex.test/a".to_string(),
                status: 200,
                location: Some("https://ex.test/b".to_string()),
                kind: "meta-refresh",
            }],
        )]);
        assert!(f.is_empty());
        // a URL that answers 200 directly has no hops at all
        assert!(run(vec![chain("https://ex.test/a", Vec::new())]).is_empty());
        // the facts being absent (no link scan) is silent
        assert!(chain_checks(&SiteInputs::default()).is_empty());
    }

    #[test]
    fn each_defect_of_one_chain_is_its_own_finding_on_the_chain_start() {
        let f = run(vec![chain(
            "http://www.ex.test/a?id=7",
            vec![
                hop("http://www.ex.test/a?id=7", 302, "http://ex.test/a?id=7"),
                hop("http://ex.test/a?id=7", 301, "http://ex.test/b"),
            ],
        )]);
        let mut codes: Vec<&str> = f.iter().map(|f| f.code).collect();
        codes.sort();
        assert_eq!(
            codes,
            ["REDIRECT_CHAIN_PARAM_LOST", "REDIRECT_CHAIN_TEMPORARY"]
        );
        assert!(f
            .iter()
            .all(|f| f.url.as_deref() == Some("http://www.ex.test/a?id=7")));
    }

    #[test]
    fn reporting_is_capped_per_code() {
        let chains: Vec<RedirectChain> = (0..MAX_REPORTED + 5)
            .map(|i| {
                chain(
                    &format!("https://ex.test/{i}"),
                    vec![hop(
                        &format!("https://ex.test/{i}"),
                        301,
                        &format!("http://ex.test/{i}"),
                    )],
                )
            })
            .collect();
        let f = run(chains);
        assert_eq!(f.len(), MAX_REPORTED);
    }

    #[test]
    fn helpers() {
        assert_eq!(
            query_pairs("https://ex.test/a?x=1&y=&z"),
            vec![
                ("x".to_string(), "1".to_string()),
                ("y".to_string(), String::new()),
                ("z".to_string(), String::new()),
            ]
        );
        assert!(query_pairs("https://ex.test/a").is_empty());
        assert_eq!(form_decode("a+b%21%zz"), "a b!%zz");
        assert_eq!(split("https://EX.test/p/q?x=1#f").path, "/p/q");
        assert_eq!(split("https://ex.test?x=1").path, "/");
        assert_eq!(
            looks_permanent("https://a.test/x", "https://a.test/x?q=1"),
            None
        );
        assert_eq!(
            looks_permanent("https://a.test/x?y=1", "https://a.test/x/?y=1"),
            Some("a trailing-slash change")
        );
        assert_eq!(
            looks_permanent("https://a.test/x?y=1", "https://a.test/x/?y=2"),
            None
        );
        assert_eq!(
            looks_permanent("https://news.test/x", "https://test/x"),
            None
        );
        assert_eq!(
            join_sample(&["a".into(), "b".into(), "c".into(), "d".into()]),
            "a; b; c; (+1 more)"
        );
    }
}
