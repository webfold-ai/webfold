//! Open-redirect and observed-http checks. Both read facts the link scan already holds:
//! `probes.linkscan.chains` (hop by hop) for redirects, and `assets` and `external` for URLs.

use super::*;

/// Query keys that conventionally carry a redirect target.
const REDIRECT_KEYS: [&str; 16] = [
    "url",
    "next",
    "redirect",
    "redirect_to",
    "redirect_uri",
    "redirect_url",
    "return",
    "return_to",
    "returnto",
    "return_url",
    "returnurl",
    "dest",
    "destination",
    "continue",
    "goto",
    "next_url",
];

/// Open redirects: a traced link carries a redirect-style parameter whose value is an absolute
/// URL on another host, and the chain shows the site redirecting to that host. Nothing is
/// requested here; a parameter that is never followed in a chain is not reported.
pub(super) fn open_redirect_findings(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut seen: BTreeSet<(String, String, String)> = BTreeSet::new();
    for chain in &inputs.probes.linkscan.chains {
        let start_host = host_of(&chain.start);
        for (key, raw) in query_pairs(&chain.start) {
            if !REDIRECT_KEYS.contains(&key.to_ascii_lowercase().as_str()) {
                continue;
            }
            let value = percent_decode(&raw);
            let lower = value.to_ascii_lowercase();
            if !(lower.starts_with("http://") || lower.starts_with("https://")) {
                continue;
            }
            let target = host_of(&value);
            if target.is_empty() || target == start_host {
                continue;
            }
            let via_hop = chain.hops.iter().any(|h| {
                h.location
                    .as_deref()
                    .is_some_and(|loc| host_of(loc) == target)
            });
            let via_final = host_of(&chain.final_url) == target && chain.final_url != chain.start;
            if !(via_hop || via_final) {
                continue;
            }
            let path = path_of(&chain.start);
            if !seen.insert((path.clone(), key.to_ascii_lowercase(), target.clone())) {
                continue;
            }
            out.push(finding(
                "security",
                "SECURITY_OPEN_REDIRECT",
                SignalSeverity::Warn,
                format!(
                    "Redirect parameter `{key}` on {path} sends visitors to external host {target} (redirect chain confirmed)"
                ),
                None,
                true,
            ));
        }
    }
    out
}

/// Plain-http URLs observed on the site: subresources of http pages, and external link targets
/// whose linking pages are all http. Subresources on https pages are mixed content, and https
/// pages linking to http are reported by the links family, so neither is repeated here.
pub(super) fn http_url_findings(inputs: &SiteInputs) -> Vec<Finding> {
    let mut urls: Vec<String> = Vec::new();
    for asset in &inputs.probes.linkscan.assets {
        if scheme_of(&asset.page) == "http" && scheme_of(&asset.url) == "http" {
            urls.push(asset.url.clone());
        }
    }
    for ext in &inputs.probes.linkscan.external {
        if scheme_of(&ext.url) == "http" && ext.sources.iter().all(|s| scheme_of(s) == "http") {
            urls.push(ext.url.clone());
        }
    }
    urls.sort();
    urls.dedup();
    if urls.is_empty() {
        return Vec::new();
    }
    vec![finding(
        "security",
        "SECURITY_HTTP_URL_OBSERVED",
        SignalSeverity::Warn,
        format!(
            "{} observed URL(s) use http: (subresources of http pages and external targets): {}",
            urls.len(),
            list(&urls)
        ),
        None,
        false,
    )]
}

/// The path of a URL, without scheme, host, query or fragment.
fn path_of(url: &str) -> String {
    super::api::path_of(url)
}

/// `key=value` pairs of a URL's query string, values left encoded.
fn query_pairs(url: &str) -> Vec<(String, String)> {
    let Some((_, query)) = url.split_once('?') else {
        return Vec::new();
    };
    query
        .split('#')
        .next()
        .unwrap_or("")
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// Percent-decoding for query values. Malformed escapes are kept as written.
fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(b) = u8::from_str_radix(hex, 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_probe::linkscan::{Hop, LinkScanFacts, RedirectChain};
    use crate::seo_rules::Probes;

    fn chain(start: &str, location: Option<&str>, final_url: &str) -> RedirectChain {
        RedirectChain {
            start: start.to_string(),
            hops: vec![Hop {
                url: start.to_string(),
                status: 302,
                location: location.map(str::to_string),
                kind: "redirect",
            }],
            final_url: final_url.to_string(),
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
        open_redirect_findings(&inputs)
    }

    #[test]
    fn confirmed_redirect_to_external_value_warns() {
        let f = run(vec![chain(
            "https://ex.test/login?next=https%3A%2F%2Fevil.test%2Fphish",
            Some("https://evil.test/phish"),
            "https://evil.test/phish",
        )]);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].code, "SECURITY_OPEN_REDIRECT");
        assert!(f[0].message.contains("evil.test"));
    }

    #[test]
    fn unfollowed_parameter_or_same_host_is_silent() {
        // Value names an external host but the chain never goes there.
        assert!(run(vec![chain(
            "https://ex.test/go?url=https%3A%2F%2Fevil.test",
            Some("https://ex.test/home"),
            "https://ex.test/home",
        )])
        .is_empty());
        // Same-host target.
        assert!(run(vec![chain(
            "https://ex.test/go?next=https%3A%2F%2Fex.test%2Fhome",
            Some("https://ex.test/home"),
            "https://ex.test/home",
        )])
        .is_empty());
    }

    #[test]
    fn non_redirect_key_is_ignored() {
        assert!(run(vec![chain(
            "https://ex.test/x?page=https%3A%2F%2Fevil.test",
            Some("https://evil.test/"),
            "https://evil.test/",
        )])
        .is_empty());
    }

    #[test]
    fn http_subresource_on_http_page_is_reported_and_https_page_is_not() {
        use crate::seo_probe::linkscan::AssetFact;
        let asset = |page: &str, url: &str| AssetFact {
            page: page.to_string(),
            kind: "image",
            url: url.to_string(),
            status: 200,
            final_url: url.to_string(),
            hops: 0,
            content_type: None,
            content_length: None,
            body_bytes: 0,
            content_encoding: None,
            cache_control: None,
            etag: false,
            last_modified: false,
            same_origin: true,
            ..Default::default()
        };
        let inputs = SiteInputs {
            probes: Probes {
                linkscan: LinkScanFacts {
                    assets: vec![
                        asset("http://ex.test/", "http://ex.test/a.png"),
                        asset("https://ex.test/", "http://ex.test/b.png"),
                    ],
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        let f = http_url_findings(&inputs);
        assert_eq!(f.len(), 1);
        assert!(f[0].message.contains("a.png"));
        assert!(!f[0].message.contains("b.png"));
        assert!(!f[0].penalized);
    }

    #[test]
    fn percent_decode_handles_escapes_and_bad_input() {
        assert_eq!(percent_decode("https%3A%2F%2Fx.test"), "https://x.test");
        assert_eq!(percent_decode("abc%zz"), "abc%zz");
        assert_eq!(percent_decode("a%"), "a%");
    }
}
