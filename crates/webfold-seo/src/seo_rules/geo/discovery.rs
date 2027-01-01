//! Discovery and access facts from the network collector: agent descriptors and API catalogues at
//! the origin root, the RSL licence named in robots.txt, how the start page answers AI user agents
//! (pay-per-crawl and network-level blocking), and the Wayback Machine snapshot. Every rule is quiet
//! when the fact it reads was not collected. The blocking and pay-per-crawl rules are policy
//! observations, so they are not penalised.
//!
//! Attribution (Orca item 898): the discovery-surface probes, the Markdown twin match, the
//! issuer-resolution check, the `_agents` records-versus-site cross-check and their honest-absence
//! behaviour are a clean-room reimplementation of is-agent-ready's audit checks onto webfold-seo's
//! probe and finding model; the upstream code is not copied. See the root NOTICE.

use super::scan::{
    attr, capped, clip, meta_contents, norm_words, sniff_html, start_tags, strip_tags, warn,
};
use crate::seo_audit::{Finding, SiteInputs};
use crate::seo_probe::net::{UaVariantFact, WellKnownFact};
use crate::seo_rules::header_of;

/// Agent descriptors that must be JSON when they exist.
const AGENT_FILES: [&str; 9] = [
    "/.well-known/ai-plugin.json",
    "/.well-known/agent.json",
    "/.well-known/agent-card.json",
    "/.well-known/mcp.json",
    "/.well-known/mcp/server-card.json",
    "/.well-known/agent-skills/index.json",
    "/.well-known/agent-readiness.json",
    "/.well-known/ard.json",
    "/.well-known/ai-catalog.json",
];
/// API descriptors that must be JSON when they exist. `/api-docs` is left out: it is often a page.
const API_DESCRIPTORS: [&str; 4] = [
    "/public-site-api.openapi.json",
    "/.well-known/api-catalog",
    "/openapi.json",
    "/swagger.json",
];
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
    if inputs
        .probes
        .net
        .contract_issues
        .contains("AGENT_ASYNC_TRACKING")
    {
        out.push(warn("AGENT_ASYNC_TRACKING","A 202 operation lacks a documented status reference. Distinguish queued work from notification acknowledgements.",None,false));
    }
    if inputs
        .probes
        .net
        .contract_issues
        .contains("AGENT_FUNCTION_SCHEMA")
    {
        out.push(warn("AGENT_FUNCTION_SCHEMA","Check unique function names, descriptions and typed inputs. Operations without arguments need no placeholder.",None,false));
    }
    if inputs
        .probes
        .net
        .contract_issues
        .contains("AGENT_RATE_LIMIT_REVIEW")
    {
        out.push(warn("AGENT_RATE_LIMIT_REVIEW","A descriptor GET lacked budget headers or a documented 429 lacked Retry-After. Check the actual operation before concluding a quota is missing.",None,false));
    }
    if inputs
        .probes
        .net
        .contract_issues
        .contains("AGENT_REPLAY_REVIEW")
    {
        out.push(warn("AGENT_REPLAY_REVIEW","A POST or PATCH has no declared replay key. Confirm whether it mutates state before proposing idempotency support.",None,false));
    }

    rsl_licence(inputs, out);
    user_agents(inputs, out);
    archive(inputs, out);
    discovery_surfaces(inputs, out);
    markdown_twin_match(inputs, out);
    dns_cross_check(inputs, out);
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
            if path.ends_with("oauth-protected-resource") {
                if let Ok(doc) = serde_json::from_str(&fact.body_prefix) {
                    invalid |= !crate::seo_probe::net::contracts::valid_lists(&doc);
                }
            }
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
    // The issuer the resource metadata names is resolved wherever it lives, across origins. The
    // upstream shape of this check is same-origin only, which reports a correctly deployed
    // cross-origin issuer (the common shape) as missing.
    let Some(issuer) = inputs.probes.net.issuer_metadata.as_ref() else {
        return;
    };
    let m = &issuer.metadata;
    let problem = if m.error.is_some() {
        Some(format!(
            "its authorization-server metadata could not be fetched ({})",
            m.error.clone().unwrap_or_default()
        ))
    } else if !(200..300).contains(&m.status) {
        Some(format!(
            "its authorization-server metadata answers HTTP {}",
            m.status
        ))
    } else if !m.parses_as_json {
        Some("its authorization-server metadata is not usable JSON".to_string())
    } else if issuer.issuer_matches == Some(false) {
        Some("its authorization-server metadata names a different issuer".to_string())
    } else {
        None
    };
    if let Some(problem) = problem {
        out.push(warn("AGENT_ISSUER_UNRESOLVED",
            format!("The origin publishes OAuth resource metadata naming the issuer {}, but {problem}; agents cannot resolve the issuer to a live authorization server", issuer.issuer_url),
            None, true));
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

/// The agent discovery surfaces whose measured absence is named, never failed. The search path
/// is matched without its query, which is how the collector records the probe.
const DISCOVERY_PATHS: [&str; 5] = [
    "/.well-known/search",
    "/.well-known/api-catalog",
    "/.well-known/agent-skills/index.json",
    "/.well-known/agent-readiness.json",
    "/.well-known/mcp/server-card.json",
];

/// The text of the page's first non-empty `<h1>`, from a bounded substring scan.
fn first_h1(html: &str) -> String {
    let body = capped(html);
    let lower = body.to_ascii_lowercase();
    for (at, _) in start_tags(body, "h1") {
        let Some(close) = lower[at..].find("</h1").map(|c| at + c) else {
            continue;
        };
        let text = strip_tags(clip(body, at, close));
        if !text.trim().is_empty() {
            return text;
        }
    }
    String::new()
}

/// The discovery surfaces a site has not published, named once as not detected. A surface that
/// answers 2xx but serves an app shell instead of its kind is reported on its own.
fn discovery_surfaces(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    if let Some(f) = well_known(inputs, "/.well-known/search")
        .filter(|f| f.error.is_none() && (200..300).contains(&f.status))
    {
        if sniff_html(&f.body_prefix) {
            out.push(warn("AGENT_SEARCH_ENDPOINT_INVALID",
                format!("{} answers 200 with an HTML page, not a search response; agents that query the advertised search endpoint get an app shell", f.url),
                None, true));
        }
    }
    let absent: Vec<&str> = DISCOVERY_PATHS
        .iter()
        .copied()
        .filter(|p| {
            well_known(inputs, p)
                .is_some_and(|f| f.error.is_none() && matches!(f.status, 404 | 410))
        })
        .collect();
    if absent.is_empty() {
        return;
    }
    let note = if absent.len() == DISCOVERY_PATHS.len() {
        "none of the agent discovery surfaces is published (not detected)"
    } else {
        "not detected on this site (404/410)"
    };
    out.push(warn(
        "AGENT_DISCOVERY_SURFACE_ABSENT",
        format!(
            "{note}: {}. These surfaces are optional; absence is reported, never failed",
            absent.join(", ")
        ),
        None,
        false,
    ));
}

/// A page that advertises a Markdown twin must be answered by a Markdown document about the
/// page itself. The match is the twin naming the page's h1 (or title) - a heuristic, since the
/// upstream check compares the twin body with its own negotiation response byte for byte and
/// the collector fetches only the advertised target.
fn markdown_twin_match(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    for twin in &inputs.probes.net.markdown_twins {
        let page = inputs.pages.iter().find(|p| p.url == twin.page_url);
        let h1 = page.map(|p| first_h1(&p.html)).unwrap_or_default();
        let title = page.map(|p| p.analysis.title.clone()).unwrap_or_default();
        let want_name = if h1.trim().is_empty() {
            title.trim()
        } else {
            h1.trim()
        };
        let want = (!want_name.is_empty()).then_some(want_name);
        let problem = if twin.error.is_some() {
            Some(format!(
                "could not be fetched ({})",
                twin.error.clone().unwrap_or_default()
            ))
        } else if !(200..300).contains(&twin.status) {
            Some(format!("answers HTTP {}", twin.status))
        } else if sniff_html(&twin.body_prefix) {
            Some("answers 200 with an HTML page, not Markdown".to_string())
        } else {
            want.and_then(|want| {
                let want = norm_words(want);
                (!want.is_empty() && !norm_words(&twin.body_prefix).contains(&want))
                    .then(|| "serves a Markdown document that does not name this page".to_string())
            })
        };
        if let Some(problem) = problem {
            out.push(warn("GEO_MARKDOWN_TWIN_MISMATCH",
                format!("The page advertises a Markdown twin at {}, which {problem}; agents that follow the alternate link get a twin that does not match the page", twin.target_url),
                Some(twin.page_url.as_str()), true));
        }
    }
}

/// The `_agents` SVCB records the site publishes must name surfaces the site actually serves.
/// Records absent (NXDOMAIN at the resolvers) are one honest not-detected row; a record whose
/// named surface the site does not serve is the defect the DNS-AID draft exists to prevent.
fn dns_cross_check(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let Some(dns) = inputs.probes.net.agent_dns.as_ref() else {
        return;
    };
    if dns.records.is_empty() {
        if dns.error.is_none() && dns.notes.is_empty() && dns.resolvers_agree == Some(true) {
            out.push(warn("AGENT_DNS_RECORDS_ABSENT",
                format!("No _agents SVCB discovery records resolve for {} (not detected); agents find the site's agent surfaces only by URL", dns.host),
                None, false));
        }
        return;
    }
    let host = url::Url::parse(&inputs.start_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()));
    let has_catalog = well_known(inputs, "/.well-known/ai-catalog.json")
        .is_some_and(|f| served(f) && f.parses_as_json && f.body_prefix.contains("\"entries\""));
    // The card must name the endpoint the record promises: the server-card schema carries it in
    // `transport.endpoint`, the current published shape in `remotes[].url`.
    let mcp_card = well_known(inputs, "/.well-known/mcp/server-card.json").is_some_and(|f| {
        served(f)
            && f.parses_as_json
            && serde_json::from_str::<serde_json::Value>(&f.body_prefix)
                .ok()
                .and_then(|card| {
                    let transport = card
                        .get("transport")
                        .and_then(|t| t.get("endpoint"))
                        .and_then(|e| e.as_str())
                        .is_some_and(|e| !e.trim().is_empty());
                    let remotes = card
                        .get("remotes")
                        .and_then(|r| r.as_array())
                        .is_some_and(|r| {
                            r.iter().any(|remote| {
                                remote
                                    .get("url")
                                    .and_then(|u| u.as_str())
                                    .is_some_and(|u| !u.trim().is_empty())
                            })
                        });
                    Some(transport || remotes)
                })
                .unwrap_or(false)
    });
    let mut problems: Vec<String> = Vec::new();
    for r in &dns.records {
        let connect = r.connect_host().to_string();
        let elsewhere = host
            .as_ref()
            .is_some_and(|h| !connect.is_empty() && &connect != h);
        for a in &r.alpn {
            if a == "h2" && inputs.probes.net.http2 == Some(false) {
                problems.push(format!("the {} record advertises alpn h2, but the site served this audit over HTTP/1.1", r.entry_point));
            }
            if a == "h3" && !inputs.probes.net.http3_advertised {
                problems.push(format!(
                    "the {} record advertises alpn h3, but the site advertises no HTTP/3",
                    r.entry_point
                ));
            }
        }
        if r.entry_point == "_mcp" && !mcp_card && !elsewhere {
            problems.push(format!("the {} record (target {connect}) names an MCP surface, but the site serves no MCP server card at /.well-known/mcp/server-card.json", r.entry_point));
        }
        if matches!(r.entry_point.as_str(), "_index" | "_entries") && !has_catalog && !elsewhere {
            problems.push(format!("the {} record names an agent index, but the site serves no readable catalog at /.well-known/ai-catalog.json", r.entry_point));
        }
    }
    for note in &dns.notes {
        problems.push(note.clone());
    }
    if let Some(agree) = dns.resolvers_agree {
        if !agree {
            problems.push("the two resolvers do not give the same records".to_string());
        }
    }
    if !problems.is_empty() {
        out.push(warn(
            "AGENT_DNS_SITE_MISMATCH",
            format!(
                "The site publishes _agents discovery records that do not match what it serves: {}",
                problems.join("; ")
            ),
            None,
            true,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_probe::net::{
        AgentDnsFacts, ApiProbeFact, IssuerMetaFact, NetFacts, SvcbRecord, TwinFact,
    };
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

    fn twin(page_url: &str, target: &str, status: u16, body: &str) -> TwinFact {
        TwinFact {
            page_url: page_url.to_string(),
            target_url: target.to_string(),
            status,
            content_type: Some("text/markdown".to_string()),
            bytes: body.len(),
            body_prefix: body.to_string(),
            error: None,
        }
    }

    #[test]
    fn an_advertised_twin_must_name_the_page_it_is_advertised_from() {
        let mut inputs = site(vec![page(
            "https://x.test/",
            "<html><head><title>Harbor notes</title></head><body><main><h1>Compost guide</h1><p>Ordinary text.</p><link rel=\"alternate\" type=\"text/markdown\" href=\"/index.md\"></main></body></html>",
        )]);
        assert!(!codes(&inputs).contains(&"GEO_MARKDOWN_TWIN_MISMATCH"));

        inputs.probes.net.markdown_twins.push(twin(
            "https://x.test/",
            "https://x.test/index.md",
            200,
            "# A different document\n\nUnrelated words entirely.\n",
        ));
        assert!(codes(&inputs).contains(&"GEO_MARKDOWN_TWIN_MISMATCH"));

        inputs.probes.net.markdown_twins[0] = twin(
            "https://x.test/",
            "https://x.test/index.md",
            200,
            "# Compost guide\n\nThe guide text, in Markdown.\n",
        );
        assert!(!codes(&inputs).contains(&"GEO_MARKDOWN_TWIN_MISMATCH"));

        inputs.probes.net.markdown_twins[0] =
            twin("https://x.test/", "https://x.test/index.md", 404, "missing");
        assert!(codes(&inputs).contains(&"GEO_MARKDOWN_TWIN_MISMATCH"));

        inputs.probes.net.markdown_twins[0] = twin(
            "https://x.test/",
            "https://x.test/index.md",
            200,
            "<!doctype html><html><body>app shell</body></html>",
        );
        assert!(codes(&inputs).contains(&"GEO_MARKDOWN_TWIN_MISMATCH"));
    }

    #[test]
    fn discovery_surfaces_are_named_when_absent_and_an_app_shell_is_flagged() {
        let mut net = NetFacts::default();
        for path in [
            "/.well-known/search?q=about",
            "/.well-known/api-catalog",
            "/.well-known/agent-skills/index.json",
            "/.well-known/agent-readiness.json",
            "/.well-known/mcp/server-card.json",
        ] {
            net.well_known.push(wk(path, 404, "text/plain", "missing"));
        }
        let c = codes(&with_net(net));
        assert!(c.contains(&"AGENT_DISCOVERY_SURFACE_ABSENT"));
        assert!(!c.contains(&"AGENT_SEARCH_ENDPOINT_INVALID"));

        let mut broken = NetFacts::default();
        broken.well_known.push(wk(
            "/.well-known/search?q=about",
            200,
            "text/html",
            "<!doctype html><html><body>app shell</body></html>",
        ));
        let c = codes(&with_net(broken));
        assert!(c.contains(&"AGENT_SEARCH_ENDPOINT_INVALID"));
        assert!(!c.contains(&"AGENT_DISCOVERY_SURFACE_ABSENT"));
    }

    #[test]
    fn the_issuer_is_resolved_wherever_it_lives() {
        let mut inputs = with_net(NetFacts::default());
        inputs.probes.net.well_known.push(wk(
            "/.well-known/oauth-protected-resource",
            200,
            "application/json",
            r#"{"resource":"https://x.test/","authorization_servers":["https://auth.x.test"]}"#,
        ));
        // No issuer fact collected: quiet.
        assert!(!codes(&inputs).contains(&"AGENT_ISSUER_UNRESOLVED"));

        let mut failed = IssuerMetaFact::default();
        failed.issuer_url = "https://auth.x.test".into();
        failed.metadata.error = Some("dns failure".into());
        inputs.probes.net.issuer_metadata = Some(failed);
        assert!(codes(&inputs).contains(&"AGENT_ISSUER_UNRESOLVED"));

        let ok_meta = wk(
            "https://auth.x.test/.well-known/oauth-authorization-server",
            200,
            "application/json",
            r#"{"issuer":"https://auth.x.test"}"#,
        );
        let mut ok = IssuerMetaFact::default();
        ok.issuer_url = "https://auth.x.test".into();
        ok.metadata = ok_meta;
        ok.issuer_matches = Some(true);
        inputs.probes.net.issuer_metadata = Some(ok);
        assert!(!codes(&inputs).contains(&"AGENT_ISSUER_UNRESOLVED"));
    }

    fn svcb(entry: &str, target: &str, alpn: &[&str]) -> SvcbRecord {
        SvcbRecord {
            entry_point: entry.to_string(),
            owner: format!("{entry}._agents.x.test"),
            priority: 1,
            target: target.to_string(),
            alpn: alpn.iter().map(|s| s.to_string()).collect(),
            port: Some(443),
            hints: Default::default(),
        }
    }

    #[test]
    fn published_dns_records_must_match_what_the_site_serves() {
        let mut inputs = with_net(NetFacts::default());
        inputs.probes.net.agent_dns = Some(AgentDnsFacts {
            host: "x.test".into(),
            records: vec![svcb("_mcp", "x.test", &["h2"])],
            resolvers_agree: Some(true),
            ..Default::default()
        });
        assert!(codes(&inputs).contains(&"AGENT_DNS_SITE_MISMATCH"));

        inputs.probes.net.well_known.push(wk(
            "/.well-known/mcp/server-card.json",
            200,
            "application/json",
            "{\"name\":\"x\",\"transport\":{\"endpoint\":\"/mcp\"}}",
        ));
        assert!(!codes(&inputs).contains(&"AGENT_DNS_SITE_MISMATCH"));

        inputs.probes.net.agent_dns.as_mut().unwrap().records[0] =
            svcb("_mcp", "other.test", &["h2"]);
        // A record that points at another host is not judged against this site's surfaces.
        assert!(!codes(&inputs).contains(&"AGENT_DNS_SITE_MISMATCH"));
    }

    #[test]
    fn dns_absence_is_named_once_and_an_unknown_is_quiet() {
        let mut inputs = with_net(NetFacts::default());
        inputs.probes.net.agent_dns = Some(AgentDnsFacts {
            host: "x.test".into(),
            resolvers_agree: Some(true),
            ..Default::default()
        });
        assert!(codes(&inputs).contains(&"AGENT_DNS_RECORDS_ABSENT"));

        inputs.probes.net.agent_dns.as_mut().unwrap().error =
            Some("no public resolver answered".into());
        assert!(!codes(&inputs).contains(&"AGENT_DNS_RECORDS_ABSENT"));
        assert!(!codes(&inputs).contains(&"AGENT_DNS_SITE_MISMATCH"));

        // No DNS facts at all: an IP fixture origin, or the probe never ran.
        let c = codes(&with_net(NetFacts::default()));
        assert!(c.iter().all(|code| !code.starts_with("AGENT_DNS")));
    }
}
