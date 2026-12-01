//! Discovery and access facts from the network collector: agent descriptors and API catalogues at
//! the origin root, the RSL licence named in robots.txt, how the start page answers AI user agents
//! (pay-per-crawl and network-level blocking), and the Wayback Machine snapshot. Every rule is quiet
//! when the fact it reads was not collected. The blocking and pay-per-crawl rules are policy
//! observations, so they are not penalised.

use super::scan::{attr, meta_contents, sniff_html, start_tags, warn};
use crate::seo_audit::{Finding, SiteInputs};
use crate::seo_probe::net::{UaVariantFact, WellKnownFact};
use crate::seo_rules::header_of;

/// Agent descriptors that must be JSON when they exist.
const AGENT_FILES: [&str; 6] = [
    "/.well-known/ai-plugin.json",
    "/.well-known/agent.json",
    "/.well-known/agent-card.json",
    "/.well-known/mcp.json",
    "/.well-known/ard.json",
    "/.well-known/ai-catalog.json",
];
/// API descriptors that must be JSON when they exist. `/api-docs` is left out: it is often a page.
const API_DESCRIPTORS: [&str; 3] = ["/.well-known/api-catalog", "/openapi.json", "/swagger.json"];
/// Bodies over this size are not parsed by the collector, so only the HTML check applies to them.
const MAX_PARSED_BYTES: usize = 1024 * 1024;
/// Training, user-action and search crawlers that the pay-per-crawl and blocking rules read.
const AI_AGENTS: [&str; 5] = [
    "GPTBot",
    "ClaudeBot",
    "Claude-User",
    "ChatGPT-User",
    "PerplexityBot",
];
/// A desktop start page with at least this many words counts as having content.
const CONTENT_WORDS: usize = 50;

/// Site-wide discovery and access checks.
pub(super) fn site(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    agent_files(inputs, out);
    resource_directory(inputs, out);
    auth_metadata(inputs, out);
    api_discovery(inputs, out);
    rsl_licence(inputs, out);
    user_agents(inputs, out);
    archive(inputs, out);
}

/// Whether the network collector ran (it leaves the user-agent list empty when offline).
fn live(inputs: &SiteInputs) -> bool {
    !inputs.probes.net.ua_variants.is_empty()
}

/// The path of a URL, or an empty string when it does not parse.
fn path_of_url(url: &str) -> String {
    url::Url::parse(url)
        .map(|u| u.path().to_string())
        .unwrap_or_default()
}

/// The collected well-known fact at `path` on the origin root.
pub(super) fn well_known<'a>(inputs: &'a SiteInputs, path: &str) -> Option<&'a WellKnownFact> {
    inputs
        .probes
        .net
        .well_known
        .iter()
        .find(|f| path_of_url(&f.url) == path)
}

/// Whether a fetched body is not the file it was asked for: an HTML app-shell fallback, or JSON
/// that does not parse. A request that failed, or a non-2xx answer, is not judged here.
fn broken_json(f: &WellKnownFact) -> bool {
    if f.error.is_some() || !(200..300).contains(&f.status) {
        return false;
    }
    sniff_html(&f.body_prefix) || (f.bytes <= MAX_PARSED_BYTES && !f.parses_as_json)
}

/// Whether a fetched body is a served file of the right kind (2xx, no error, not HTML).
fn served(f: &WellKnownFact) -> bool {
    f.error.is_none() && (200..300).contains(&f.status) && !sniff_html(&f.body_prefix)
}

/// Agent descriptors that answer 200 with something other than JSON.
fn agent_files(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let bad: Vec<&str> = AGENT_FILES
        .into_iter()
        .filter(|p| well_known(inputs, p).is_some_and(broken_json))
        .collect();
    if !bad.is_empty() {
        out.push(warn(
            "AGENT_WELL_KNOWN_INVALID",
            format!(
                "{} answer 200 but are not JSON (an HTML app-shell fallback or an unparsable body); agents that read them get no descriptor",
                bad.join(", ")
            ),
            None,
            false,
        ));
    }
}

/// A missing root directory is advisory, not a failure of the API or of linked discovery.
/// Only explicit absence of both conventional paths is judged. A same-origin rel=ard link
/// suppresses that finding even when its custom target was not fetched; it is not a pass signal.
fn resource_directory(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let absent = ["/.well-known/ard.json", "/.well-known/ai-catalog.json"]
        .into_iter()
        .all(|path| {
            well_known(inputs, path)
                .is_some_and(|f| f.error.is_none() && matches!(f.status, 404 | 410))
        });
    if !absent {
        return;
    }
    let linked = inputs.pages.first().is_some_and(|page| {
        let Ok(base) = url::Url::parse(&page.url) else {
            return false;
        };
        start_tags(&page.html, "link").iter().any(|(_, tag)| {
            attr(tag, "rel").is_some_and(|rel| {
                rel.split_whitespace()
                    .any(|r| r.eq_ignore_ascii_case("ard"))
            }) && attr(tag, "href")
                .and_then(|href| base.join(&href).ok())
                .is_some_and(|target| {
                    matches!(target.scheme(), "http" | "https")
                        && target.origin() == base.origin()
                        && target.username().is_empty()
                        && target.password().is_none()
                })
        })
    });
    if !linked {
        out.push(warn("AGENT_RESOURCE_DIRECTORY_MISSING",
            "Both /.well-known/ard.json and /.well-known/ai-catalog.json return 404/410, and the start page has no same-origin rel=ard link; publish a directory of actual developer resources",
            None, false));
    }
}

/// Validate only documents that the origin actually publishes. Missing OAuth metadata on a
/// public or API-key-only service is not a failure. No issuer endpoints are followed here.
fn auth_metadata(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    for path in [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-authorization-server",
    ] {
        let Some(fact) = well_known(inputs, path)
            .filter(|f| f.error.is_none() && (200..300).contains(&f.status))
        else {
            continue;
        };
        let mut invalid = broken_json(fact);
        // Prefix-only parsing must never classify a truncated, otherwise valid document.
        #[cfg(feature = "native")]
        if fact.parses_as_json && fact.bytes <= fact.body_prefix.len() {
            let key = if path.ends_with("oauth-protected-resource") {
                "resource"
            } else {
                "issuer"
            };
            invalid |= serde_json::from_str::<serde_json::Value>(&fact.body_prefix)
                .ok()
                .and_then(|value| value.get(key)?.as_str().map(str::to_owned))
                .and_then(|value| url::Url::parse(&value).ok())
                .is_none_or(|uri| {
                    uri.scheme() != "https"
                        || uri.host_str().is_none()
                        || !uri.username().is_empty()
                        || uri.password().is_some()
                        || uri.fragment().is_some()
                });
        }
        if invalid {
            out.push(warn("AGENT_AUTH_METADATA_INVALID",
                format!("{path} answers 2xx but is not usable JSON metadata with an HTTPS resource/issuer identity; this check does not verify token acceptance or the issuer deployment"),
                None, false));
        }
    }
    let published_resource = well_known(inputs, "/.well-known/oauth-protected-resource")
        .is_some_and(|f| served(f) && f.parses_as_json);
    if published_resource
        && well_known(inputs, "/auth.md")
            .is_some_and(|f| f.error.is_none() && matches!(f.status, 404 | 410))
    {
        out.push(warn("AGENT_AUTH_DOC_MISSING",
            "The origin publishes OAuth resource metadata but /auth.md returns 404/410; document its actual credential, scope, error and revocation paths without inventing registration endpoints",
            None, false));
    }
}

/// API catalogue and OpenAPI or Swagger documents that are not JSON, and a JSON API with no
/// descriptor at the origin root (only with a probe that showed the JSON API answering).
fn api_discovery(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let bad: Vec<&str> = API_DESCRIPTORS
        .into_iter()
        .filter(|p| well_known(inputs, p).is_some_and(broken_json))
        .collect();
    if !bad.is_empty() {
        out.push(warn(
            "AGENT_API_DESCRIPTOR_INVALID",
            format!(
                "{} answer 200 but are not JSON; an API catalogue or OpenAPI document must parse",
                bad.join(", ")
            ),
            None,
            false,
        ));
    }
    let json_api = inputs
        .probes
        .net
        .api_probes
        .iter()
        .find(|p| p.error.is_none() && (200..300).contains(&p.status) && p.looks_like_json);
    let described = API_DESCRIPTORS.into_iter().any(|p| {
        well_known(inputs, p)
            .is_some_and(|f| f.error.is_none() && (200..300).contains(&f.status) && !broken_json(f))
    });
    if let Some(api) = json_api {
        if !described {
            out.push(warn(
                "AGENT_API_UNDESCRIBED",
                format!(
                    "{} serves JSON, but no API catalogue, OpenAPI or Swagger document answers at the origin root",
                    api.url
                ),
                None,
                false,
            ));
        }
    }
}

/// The absolute `License:` URL robots.txt names (the RSL licence). Only the first such line counts.
fn license_line(robots: &str) -> Option<String> {
    robots.lines().find_map(|line| {
        let line = line.trim();
        let value = line.get(8..)?.trim();
        let is_license = line
            .get(..8)
            .is_some_and(|k| k.eq_ignore_ascii_case("license:"));
        (is_license && (value.starts_with("https://") || value.starts_with("http://")))
            .then(|| value.to_string())
    })
}

/// The RSL licence named in robots.txt must be served as an RSL document (an `<rsl>` root).
fn rsl_licence(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let Some(robots) = inputs.probes.robots.as_ref() else {
        return;
    };
    if !(200..300).contains(&robots.status) {
        return;
    }
    let Some(license) = license_line(&robots.body) else {
        return;
    };
    match inputs.probes.net.rsl_licence.as_ref() {
        None => {
            if live(inputs) {
                out.push(warn(
                    "AGENT_RSL_LICENCE_INVALID",
                    format!(
                        "robots.txt declares the RSL licence {license}, but that document could not be fetched in this audit"
                    ),
                    None,
                    false,
                ));
            }
        }
        Some(f) => {
            let problem = if f.error.is_some() || !(200..300).contains(&f.status) {
                Some(format!("returns HTTP {}", f.status))
            } else if sniff_html(&f.body_prefix) {
                Some("is an HTML page, not an RSL document".to_string())
            } else if !f.body_prefix.to_ascii_lowercase().contains("<rsl") {
                Some("has no <rsl> root element".to_string())
            } else {
                None
            };
            if let Some(problem) = problem {
                out.push(warn(
                    "AGENT_RSL_LICENCE_INVALID",
                    format!("The RSL licence {} named in robots.txt {problem}", f.url),
                    None,
                    false,
                ));
            }
        }
    }
}

/// The agent's start-page response, if it was collected.
fn agent<'a>(uas: &'a [UaVariantFact], name: &str) -> Option<&'a UaVariantFact> {
    uas.iter()
        .find(|u| u.agent == name && u.error.is_none() && u.status != 0)
}

/// Whether a user-agent response carries a price or a payment requirement.
fn priced(u: &UaVariantFact) -> bool {
    u.status == 402
        || header_of(&u.headers, "crawler-price").is_some()
        || header_of(&u.headers, "crawler-max-price").is_some()
}

/// Whether a user-agent response refuses or challenges the agent at the network level.
fn refused(u: &UaVariantFact, desktop_words: usize) -> bool {
    let challenged = header_of(&u.headers, "cf-mitigated").is_some();
    let status_refused = matches!(u.status, 401 | 403 | 429);
    let empty =
        (200..300).contains(&u.status) && u.word_count == 0 && desktop_words >= CONTENT_WORDS;
    challenged || status_refused || empty
}

/// Pay-per-crawl (HTTP 402 or price headers) and network-level blocking of AI agents, judged
/// against the desktop browser entry, which must get the page with content.
fn user_agents(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let uas = &inputs.probes.net.ua_variants;
    let Some(desktop) =
        agent(uas, "Desktop Chrome").filter(|d| (200..300).contains(&d.status) && d.word_count > 0)
    else {
        return;
    };
    let mut pay: Vec<String> = Vec::new();
    let mut blocked: Vec<String> = Vec::new();
    for name in AI_AGENTS {
        let Some(u) = agent(uas, name) else {
            continue;
        };
        if priced(u) {
            pay.push(format!("{name} (HTTP {})", u.status));
        } else if refused(u, desktop.word_count) {
            let why = if header_of(&u.headers, "cf-mitigated").is_some() {
                format!("HTTP {}, challenge header", u.status)
            } else {
                format!("HTTP {}", u.status)
            };
            blocked.push(format!("{name} ({why})"));
        }
    }
    if !pay.is_empty() {
        out.push(warn(
            "AGENT_PAY_PER_CRAWL",
            format!(
                "The start page asks {} for payment (HTTP 402 or crawler-price headers) while the desktop browser gets it free; this is a pay-per-crawl policy",
                pay.join(", ")
            ),
            None,
            false,
        ));
    }
    if !blocked.is_empty() {
        out.push(warn(
            "AGENT_UA_BLOCKED",
            format!(
                "The start page refuses or challenges {} while the desktop browser gets the content; this is a server or CDN block, separate from robots.txt",
                blocked.join(", ")
            ),
            None,
            false,
        ));
    }
}

/// No Wayback Machine snapshot of the start page (only a completed lookup with no result counts).
fn archive(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    if inputs.probes.net.wayback_available == Some(false) {
        out.push(warn(
            "AGENT_ARCHIVE_NOT_INDEXED",
            "The Wayback Machine holds no snapshot of the start page; the page is not in a public archive that agents and researchers can read",
            None,
            false,
        ));
    }
}

/// The two Markdown twin paths of a page path, as the collector probes them.
fn twin_paths(path: &str) -> Vec<String> {
    if path == "/" {
        vec!["/index.md".to_string()]
    } else if path.ends_with('/') {
        vec![format!("{path}index.md")]
    } else {
        vec![format!("{path}.md"), format!("{path}/index.md")]
    }
}

/// The start page's Markdown twin, when the origin serves it as a file (2xx, not HTML).
pub(super) fn start_twin_served(inputs: &SiteInputs) -> bool {
    let trimmed = path_of_url(&inputs.start_url);
    let trimmed = trimmed.trim_end_matches('/');
    let twins = if trimmed.is_empty() {
        vec!["/index.md".to_string()]
    } else {
        twin_paths(trimmed)
    };
    inputs.probes.net.well_known.iter().any(|f| {
        served(f)
            && twins.contains(&path_of_url(&f.url))
            && (f
                .content_type
                .as_deref()
                .is_some_and(|c| c.contains("markdown"))
                || f.bytes > 0)
    })
}

/// The Open Graph `og:type` values of a page, lowercase.
pub(super) fn og_types(html: &str) -> Vec<String> {
    meta_contents(html, &["og:type"])
        .into_iter()
        .map(|v| v.trim().to_ascii_lowercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_probe::net::{ApiProbeFact, NetFacts};
    use crate::seo_rules::geo::testutil::{codes, page, site};
    use crate::seo_rules::Probe;

    fn wk(path: &str, status: u16, ct: &str, body: &str) -> WellKnownFact {
        WellKnownFact {
            url: format!("https://x.test{path}"),
            status,
            content_type: Some(ct.to_string()),
            bytes: body.len(),
            body_prefix: body.to_string(),
            parses_as_json: serde_json::from_str::<serde_json::Value>(body).is_ok(),
            error: None,
        }
    }

    fn ua(agent: &str, status: u16, word_count: usize, headers: &[(&str, &str)]) -> UaVariantFact {
        UaVariantFact {
            agent: agent.to_string(),
            status,
            bytes: 10,
            title: String::new(),
            text_hash: String::new(),
            canonical: None,
            robots_meta: None,
            word_count,
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            link_count: 0,
            error: None,
            ..Default::default()
        }
    }

    fn with_net(net: NetFacts) -> SiteInputs {
        let mut inputs = site(vec![page(
            "https://x.test/",
            "<html><body><p>Hi</p></body></html>",
        )]);
        inputs.probes.net = net;
        inputs
    }

    #[test]
    fn agent_descriptor_html_fallback_is_flagged_and_json_is_not() {
        let mut net = NetFacts::default();
        net.well_known.push(wk(
            "/.well-known/agent.json",
            200,
            "text/html",
            "<!doctype html><html></html>",
        ));
        assert!(codes(&with_net(net)).contains(&"AGENT_WELL_KNOWN_INVALID"));

        let mut ok = NetFacts::default();
        ok.well_known.push(wk(
            "/.well-known/agent.json",
            200,
            "application/json",
            "{\"name\":\"x\"}",
        ));
        assert!(!codes(&with_net(ok)).contains(&"AGENT_WELL_KNOWN_INVALID"));
    }

    #[test]
    fn quiet_on_default_probes() {
        let c = codes(&site(vec![page(
            "https://x.test/",
            "<html><body><p>Hi</p></body></html>",
        )]));
        for code in [
            "AGENT_WELL_KNOWN_INVALID",
            "AGENT_API_DESCRIPTOR_INVALID",
            "AGENT_API_UNDESCRIBED",
            "AGENT_RSL_LICENCE_INVALID",
            "AGENT_PAY_PER_CRAWL",
            "AGENT_UA_BLOCKED",
            "AGENT_ARCHIVE_NOT_INDEXED",
            "AGENT_RESOURCE_DIRECTORY_MISSING",
            "AGENT_AUTH_METADATA_INVALID",
            "AGENT_AUTH_DOC_MISSING",
        ] {
            assert!(!c.contains(&code), "{code}");
        }
    }

    #[test]
    fn resource_directory_requires_observed_absence_and_respects_linked_discovery() {
        let mut net = NetFacts::default();
        for path in ["/.well-known/ard.json", "/.well-known/ai-catalog.json"] {
            net.well_known.push(wk(path, 404, "text/plain", "missing"));
        }
        let mut input = with_net(net);
        assert!(codes(&input).contains(&"AGENT_RESOURCE_DIRECTORY_MISSING"));
        input.pages[0].html = "<link rel=\"alternate ARD\" href=\"/resources.json\">".into();
        assert!(!codes(&input).contains(&"AGENT_RESOURCE_DIRECTORY_MISSING"));
        input.pages[0].html =
            "<link rel=\"ard\" href=\"https://other.test/resources.json\">".into();
        assert!(codes(&input).contains(&"AGENT_RESOURCE_DIRECTORY_MISSING"));
        input.probes.net.well_known[0].error = Some("timeout".into());
        assert!(!codes(&input).contains(&"AGENT_RESOURCE_DIRECTORY_MISSING"));
        input.probes.net.well_known[0] = wk(
            "/.well-known/ard.json",
            200,
            "text/html",
            "<html>fallback</html>",
        );
        assert!(codes(&input).contains(&"AGENT_WELL_KNOWN_INVALID"));
    }

    #[test]
    fn published_auth_metadata_and_missing_walkthrough_are_distinct() {
        let mut net = NetFacts::default();
        net.well_known.push(wk(
            "/.well-known/oauth-protected-resource",
            200,
            "application/json",
            "{}",
        ));
        net.well_known
            .push(wk("/auth.md", 404, "text/plain", "missing"));
        let mut input = with_net(net);
        assert!(codes(&input).contains(&"AGENT_AUTH_METADATA_INVALID"));
        assert!(codes(&input).contains(&"AGENT_AUTH_DOC_MISSING"));
        input.probes.net.well_known[0] = wk(
            "/.well-known/oauth-protected-resource",
            200,
            "application/json",
            r#"{"resource":"https://api.x.test/mcp"}"#,
        );
        input.probes.net.well_known[1] = wk(
            "/auth.md",
            200,
            "text/markdown",
            "# Authentication\nUse the existing credentials.",
        );
        assert!(!codes(&input).contains(&"AGENT_AUTH_METADATA_INVALID"));
        assert!(!codes(&input).contains(&"AGENT_AUTH_DOC_MISSING"));
        input.probes.net.well_known[0].bytes = 30_000;
        input.probes.net.well_known[0].body_prefix = "{\"resource\":".into();
        assert!(
            !codes(&input).contains(&"AGENT_AUTH_METADATA_INVALID"),
            "truncated prefix is not an invalid document"
        );
    }

    #[test]
    fn json_api_without_descriptor_is_reported_and_described_api_is_not() {
        let api = ApiProbeFact {
            url: "https://x.test/api".to_string(),
            status: 200,
            content_type: Some("application/json".to_string()),
            body_prefix: "{}".to_string(),
            looks_like_json: true,
            error: None,
            ..Default::default()
        };
        let mut net = NetFacts::default();
        net.api_probes.push(api.clone());
        assert!(codes(&with_net(net)).contains(&"AGENT_API_UNDESCRIBED"));

        let mut described = NetFacts::default();
        described.api_probes.push(api);
        described.well_known.push(wk(
            "/openapi.json",
            200,
            "application/json",
            "{\"openapi\":\"3.1.0\"}",
        ));
        assert!(!codes(&with_net(described)).contains(&"AGENT_API_UNDESCRIBED"));
    }

    #[test]
    fn rsl_licence_must_be_an_rsl_document() {
        let mut inputs = with_net(NetFacts::default());
        inputs.probes.robots = Some(Probe {
            url: "https://x.test/robots.txt".to_string(),
            status: 200,
            headers: Vec::new(),
            body: "User-agent: *\nAllow: /\nLicense: https://x.test/rsl.xml\n".to_string(),
        });
        // Declared but not fetched in a live audit.
        inputs
            .probes
            .net
            .ua_variants
            .push(ua("Desktop Chrome", 200, 100, &[]));
        assert!(codes(&inputs).contains(&"AGENT_RSL_LICENCE_INVALID"));

        inputs.probes.net.rsl_licence = Some(wk(
            "/rsl.xml",
            200,
            "application/xml",
            "<?xml version=\"1.0\"?><rsl></rsl>",
        ));
        assert!(!codes(&inputs).contains(&"AGENT_RSL_LICENCE_INVALID"));

        inputs.probes.net.rsl_licence =
            Some(wk("/rsl.xml", 200, "application/xml", "<?xml?><feed/>"));
        assert!(codes(&inputs).contains(&"AGENT_RSL_LICENCE_INVALID"));
    }

    #[test]
    fn pay_per_crawl_and_blocking_are_separate() {
        let mut net = NetFacts::default();
        net.ua_variants = vec![
            ua("Desktop Chrome", 200, 300, &[]),
            ua("GPTBot", 402, 0, &[]),
            ua("ClaudeBot", 403, 0, &[("cf-mitigated", "challenge")]),
            ua("PerplexityBot", 200, 300, &[]),
        ];
        let c = codes(&with_net(net));
        assert!(c.contains(&"AGENT_PAY_PER_CRAWL"));
        assert!(c.contains(&"AGENT_UA_BLOCKED"));

        let mut ok = NetFacts::default();
        ok.ua_variants = vec![
            ua("Desktop Chrome", 200, 300, &[]),
            ua("GPTBot", 200, 300, &[]),
        ];
        let c = codes(&with_net(ok));
        assert!(!c.contains(&"AGENT_PAY_PER_CRAWL"));
        assert!(!c.contains(&"AGENT_UA_BLOCKED"));
    }

    #[test]
    fn archive_gap_needs_a_completed_negative_lookup() {
        let mut net = NetFacts::default();
        net.wayback_available = Some(false);
        assert!(codes(&with_net(net)).contains(&"AGENT_ARCHIVE_NOT_INDEXED"));
        let mut unknown = NetFacts::default();
        unknown.wayback_available = None;
        assert!(!codes(&with_net(unknown)).contains(&"AGENT_ARCHIVE_NOT_INDEXED"));
    }

    #[test]
    fn twin_paths_follow_the_collector() {
        assert_eq!(
            twin_paths("/blog/post"),
            vec!["/blog/post.md", "/blog/post/index.md"]
        );
        assert_eq!(twin_paths("/docs/"), vec!["/docs/index.md"]);
    }
}
