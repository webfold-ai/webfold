//! The individual network probes. Each one takes the shared `Budget`, makes its requests through
//! `cx.backend` (see `request::get`), and returns facts with no judgement attached.

use super::dns::{AgentDnsFacts, SvcbRecord};
use super::html::{attr, has_amp_marker, href_for_rel, start_tags};
use super::request::{
    analyse_body, get, header, keep_headers, options, parse_json, parses_as_json, prefix, Budget,
    TIMEOUT_MS, WAYBACK_TIMEOUT_MS,
};
use super::{
    ApiProbeFact, CompressionFact, IssuerMetaFact, ManifestFact, TwinFact, UaVariantFact,
    UrlShapeFact, WellKnownFact,
};
use crate::html_extract::resolve;
use crate::seo_audit::CrawledPage;
use crate::seo_probe::ProbeCx;

/// Most text subresources (stylesheets and scripts) whose encoding is compared.
const MAX_TEXT_SUBRESOURCES: usize = 10;
/// Body bytes kept for a well-known or discovery probe.
const WELL_KNOWN_PREFIX: usize = 16 * 1024;
/// Body bytes kept for an API exposure probe.
const API_PREFIX: usize = 2 * 1024;
/// Largest identity body whose length is reported. Above it the length is `None`.
const IDENTITY_CAP: usize = 2 * 1024 * 1024;
/// Response headers kept for each user-agent variant.
const UA_HEADERS: &[&str] = &[
    "content-type",
    "x-robots-tag",
    "vary",
    "crawler-price",
    "crawler-max-price",
    "crawler-exposed",
    "www-authenticate",
    "cf-mitigated",
    "retry-after",
];

/// The user agents whose start-page responses are compared. Public, documented crawler and
/// browser strings; no contact details are sent.
pub(super) const UA_VARIANTS: [(&str, &str); 9] = [
    (
        "Googlebot",
        "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)",
    ),
    (
        "Bingbot",
        "Mozilla/5.0 (compatible; bingbot/2.0; +http://www.bing.com/bingbot.htm)",
    ),
    (
        "GPTBot",
        "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko; compatible; GPTBot/1.2; +https://openai.com/gptbot)",
    ),
    (
        "ClaudeBot",
        "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko; compatible; ClaudeBot/1.0; +claudebot@anthropic.com)",
    ),
    (
        "Claude-User",
        "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko; compatible; Claude-User/1.0; +Claude-User@anthropic.com)",
    ),
    (
        "ChatGPT-User",
        "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko; compatible; ChatGPT-User/1.0; +https://openai.com/bot)",
    ),
    (
        "PerplexityBot",
        "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko; compatible; PerplexityBot/1.0; +https://perplexity.ai/perplexitybot)",
    ),
    (
        "Mobile Safari",
        "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1",
    ),
    (
        "Desktop Chrome",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36",
    ),
];

/// Well-known and discovery paths probed at the origin root.
pub(super) const WELL_KNOWN_PATHS: [&str; 30] = [
    "/.well-known/security.txt",
    "/security.txt",
    "/.well-known/ai-plugin.json",
    "/.well-known/agent.json",
    "/.well-known/agent-card.json",
    "/.well-known/agents.json",
    "/.well-known/ard.json",
    "/.well-known/ai-catalog.json",
    // The agent discovery surfaces of the DNS-AID and skills drafts (Orca item 898): the MCP
    // server card, the published skills index, the readiness convention file, and the agent
    // search endpoint. Absence of any of them is honest silence, never a failure.
    "/.well-known/mcp/server-card.json",
    "/.well-known/agent-skills/index.json",
    "/.well-known/agent-readiness.json",
    "/.well-known/search?q=about",
    "/.well-known/oauth-protected-resource",
    "/.well-known/oauth-authorization-server",
    "/.well-known/mcp.json",
    "/.well-known/api-catalog",
    "/.well-known/openid-configuration",
    "/.well-known/change-password",
    "/openapi.json",
    "/public-site-api.openapi.json",
    "/swagger.json",
    "/api-docs",
    "/llms-full.txt",
    "/agents.md",
    "/auth.md",
    "/AGENTS.md",
    "/robots.txt",
    "/humans.txt",
    "/manifest.json",
    "/site.webmanifest",
];

/// Read-only API exposure paths (GET only, no credentials). The GraphQL paths get three GET
/// queries each, all percent-encoded: `{__typename}`, the introspection `{__schema{types{name}}}`,
/// and `mutation{__typename}`, which asks only for `__typename` and changes nothing.
const GRAPHQL_PATHS: [&str; 2] = ["/graphql", "/api/graphql"];
const TYPENAME_QUERY: &str = "%7B__typename%7D";
const INTROSPECTION_QUERY: &str = "%7B__schema%7Btypes%7Bname%7D%7D%7D";
const MUTATION_QUERY: &str = "mutation%7B__typename%7D";
const API_PATHS: [&str; 11] = [
    "/actuator",
    "/actuator/health",
    "/actuator/env",
    "/api",
    "/api/v1",
    "/api/users",
    "/api/me",
    "/.git/config",
    "/server-info",
    "/rest/v1/",
    "/auth/v1/settings",
];

/// Whether `url` is an absolute http or https URL.
pub(super) fn is_http(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// Whether the element's `rel` attribute, split on whitespace, contains `rel`.
fn has_rel(attrs: &[(String, String)], rel: &str) -> bool {
    attr(attrs, "rel").is_some_and(|value| {
        value
            .split_whitespace()
            .any(|token| token.eq_ignore_ascii_case(rel))
    })
}

/// Stylesheet and script URLs named by the start page, resolved against the start URL. Only
/// http and https URLs, deduplicated, in stylesheet-then-script order, at most ten.
pub(super) fn text_subresources(start: &str, html: &str) -> Vec<(String, &'static str)> {
    let mut found: Vec<(String, &'static str)> = Vec::new();
    for attrs in start_tags(html, "link") {
        if !has_rel(&attrs, "stylesheet") {
            continue;
        }
        if let Some(href) = attr(&attrs, "href")
            .map(str::trim)
            .filter(|h| !h.is_empty())
        {
            found.push((resolve(start, href), "stylesheet"));
        }
    }
    for attrs in start_tags(html, "script") {
        if let Some(src) = attr(&attrs, "src").map(str::trim).filter(|s| !s.is_empty()) {
            found.push((resolve(start, src), "script"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    found.retain(|(url, _)| is_http(url) && seen.insert(url.clone()));
    found.truncate(MAX_TEXT_SUBRESOURCES);
    found
}

fn capped(len: usize) -> Option<u64> {
    (len <= IDENTITY_CAP).then_some(len as u64)
}

/// Per target: one request that asks for `gzip, br, zstd`, then one plain request. The encoded
/// request carries an `extra_headers` entry that replaces the backend's `Accept-Encoding:
/// identity`. Returns the facts and the start page's identity response headers.
pub(super) fn compression(
    cx: &ProbeCx<'_>,
    budget: &mut Budget,
    targets: &[(String, &'static str)],
) -> (Vec<CompressionFact>, Option<Vec<(String, String)>>) {
    let mut facts = Vec::new();
    let mut start_headers = None;
    for (url, kind) in targets {
        let mut fact = CompressionFact {
            url: url.clone(),
            kind: kind.to_string(),
            content_encoding: None,
            encoded_bytes: None,
            identity_bytes: None,
            error: None,
        };
        let mut encoded = options(true, TIMEOUT_MS);
        encoded.extra_headers = Some(vec![(
            "Accept-Encoding".to_string(),
            "gzip, br, zstd".to_string(),
        )]);
        match get(cx, budget, url, &encoded) {
            Ok(resp) => {
                fact.content_encoding = header(&resp.headers, "content-encoding");
                fact.encoded_bytes = capped(resp.body.len());
            }
            Err(e) => fact.error = Some(format!("encoded request: {e}")),
        }
        match get(cx, budget, url, &options(true, TIMEOUT_MS)) {
            Ok(resp) => {
                fact.identity_bytes = capped(resp.body.len());
                if url == cx.start {
                    start_headers = Some(resp.headers);
                }
            }
            Err(e) => {
                let note = format!("identity request: {e}");
                fact.error = Some(match fact.error.take() {
                    Some(prev) => format!("{prev}; {note}"),
                    None => note,
                });
            }
        }
        facts.push(fact);
    }
    (facts, start_headers)
}

/// The start page requested once per user agent in `UA_VARIANTS`.
pub(super) fn ua_variants(cx: &ProbeCx<'_>, budget: &mut Budget) -> Vec<UaVariantFact> {
    let mut out = Vec::new();
    for (agent, ua) in UA_VARIANTS {
        let mut opts = options(true, TIMEOUT_MS);
        opts.user_agent = Some(ua.to_string());
        let fact = match get(cx, budget, cx.start, &opts) {
            Ok(resp) => {
                let html = String::from_utf8_lossy(&resp.body);
                let body = analyse_body(cx.start, &html);
                UaVariantFact {
                    agent: agent.to_string(),
                    status: resp.status,
                    bytes: resp.body.len(),
                    title: body.title,
                    text_hash: body.text_hash,
                    canonical: body.canonical,
                    robots_meta: body.robots_meta,
                    word_count: body.word_count,
                    headers: keep_headers(&resp.headers, UA_HEADERS),
                    link_count: body.link_count,
                    jsonld_types: body.jsonld_types,
                    error: None,
                }
            }
            Err(e) => UaVariantFact {
                agent: agent.to_string(),
                status: 0,
                bytes: 0,
                title: String::new(),
                text_hash: String::new(),
                canonical: None,
                robots_meta: None,
                word_count: 0,
                headers: Vec::new(),
                link_count: 0,
                jsonld_types: Vec::new(),
                error: Some(e),
            },
        };
        out.push(fact);
    }
    out
}

/// One well-known or discovery response, with the full body kept for the caller's own reading
/// (robots.txt license lines, manifest fields) and dropped with the `Probed` value.
pub(super) struct Probed {
    pub fact: WellKnownFact,
    has_budget: bool,
    pub body: Vec<u8>,
    pub json: Option<serde_json::Value>,
}

/// GET one URL, following redirects, and record its status, type, prefix and JSON validity.
pub(super) fn probe_resource(cx: &ProbeCx<'_>, budget: &mut Budget, url: &str) -> Probed {
    match get(cx, budget, url, &options(true, TIMEOUT_MS)) {
        Ok(resp) => {
            let json = parse_json(&resp.body);
            let shown = &resp.body[..resp.body.len().min(WELL_KNOWN_PREFIX)];
            Probed {
                fact: WellKnownFact {
                    url: url.to_string(),
                    status: resp.status,
                    content_type: header(&resp.headers, "content-type"),
                    bytes: resp.body.len(),
                    body_prefix: prefix(&String::from_utf8_lossy(shown), WELL_KNOWN_PREFIX),
                    parses_as_json: json.is_some(),
                    error: None,
                },
                has_budget: ["ratelimit", "ratelimit-remaining", "x-ratelimit-remaining"]
                    .iter()
                    .any(|name| header(&resp.headers, name).is_some_and(|s| !s.trim().is_empty())),
                body: resp.body,
                json,
            }
        }
        Err(e) => Probed {
            fact: WellKnownFact {
                url: url.to_string(),
                status: 0,
                content_type: None,
                bytes: 0,
                body_prefix: String::new(),
                parses_as_json: false,
                error: Some(e),
            },
            has_budget: false,
            body: Vec::new(),
            json: None,
        },
    }
}

/// The two markdown twins of the start page: `<path>.md` and `<path>/index.md`, or `index.md`
/// for a path that already ends in a slash. Query and fragment are dropped.
pub(super) fn markdown_twins(start: &str) -> Vec<String> {
    let Ok(mut url) = url::Url::parse(start) else {
        return Vec::new();
    };
    let path = url.path().to_string();
    let paths = if path == "/" {
        vec!["/index.md".to_string()]
    } else if path.ends_with('/') {
        vec![format!("{path}index.md")]
    } else {
        vec![format!("{path}.md"), format!("{path}/index.md")]
    };
    paths
        .into_iter()
        .map(|p| {
            url.set_path(&p);
            url.set_query(None);
            url.set_fragment(None);
            url.to_string()
        })
        .collect()
}

/// The `License:` URL the origin's robots.txt names (the RSL licence), if any. Only the first
/// such line is used.
pub(super) fn robots_license(robots: &str, start: &str) -> Option<String> {
    robots
        .lines()
        .find_map(|line| {
            let line = line.trim();
            if line.len() < 8
                || !line.is_char_boundary(8)
                || !line[..8].eq_ignore_ascii_case("license:")
            {
                return None;
            }
            let value = line[8..].trim();
            (!value.is_empty()).then(|| resolve(start, value))
        })
        .filter(|url| is_http(url))
}

/// Result of the well-known sweep.
#[derive(Debug, Default)]
pub(super) struct WellKnownSweep {
    pub facts: Vec<WellKnownFact>,
    pub contract_issues: std::collections::BTreeSet<&'static str>,
    pub rsl_licence: Option<WellKnownFact>,
    pub manifest: Option<ManifestFact>,
}

/// Probes the well-known paths, the manifest the start page links, the markdown twins, and the
/// RSL licence named in robots.txt. A URL reached twice is requested once.
pub(super) fn well_known(
    cx: &ProbeCx<'_>,
    budget: &mut Budget,
    start_html: &str,
) -> WellKnownSweep {
    let origin = cx.origin.trim_end_matches('/');
    let mut urls: Vec<String> = WELL_KNOWN_PATHS
        .iter()
        .map(|p| format!("{origin}{p}"))
        .collect();
    let manifest_link = href_for_rel(&start_tags(start_html, "link"), "manifest")
        .map(|href| resolve(cx.start, &href))
        .filter(|url| is_http(url));
    if let Some(link) = &manifest_link {
        urls.push(link.clone());
    }
    urls.extend(markdown_twins(cx.start));
    let mut seen = std::collections::HashSet::new();
    urls.retain(|u| seen.insert(u.clone()));

    let probed: Vec<Probed> = urls
        .iter()
        .map(|url| probe_resource(cx, budget, url))
        .collect();

    let robots_url = format!("{origin}/robots.txt");
    let rsl_licence = probed
        .iter()
        .find(|p| p.fact.url == robots_url)
        .and_then(|p| robots_license(&String::from_utf8_lossy(&p.body), cx.start))
        .map(|url| probe_resource(cx, budget, &url).fact);

    let manifest = match &manifest_link {
        Some(link) => probed
            .iter()
            .find(|p| &p.fact.url == link)
            .map(|p| manifest_fact(p)),
        None => ["/manifest.json", "/site.webmanifest"]
            .iter()
            .map(|path| format!("{origin}{path}"))
            .find_map(|url| {
                probed
                    .iter()
                    .find(|p| p.fact.url == url && p.fact.status == 200 && p.json.is_some())
            })
            .map(manifest_fact),
    };

    // Inspect the full parsed document before discarding the response. Never
    // infer missing fields from a 16 KiB prefix or call the advertised routes.
    let mut contract_issues = std::collections::BTreeSet::new();
    for p in &probed {
        if p.fact.status != 200 {
            continue;
        }
        let Some(path) = p.fact.url.strip_prefix(origin) else {
            continue;
        };
        if !matches!(
            path,
            "/openapi.json" | "/public-site-api.openapi.json" | "/swagger.json"
        ) {
            continue;
        }
        if let Some(spec) = p
            .json
            .as_ref()
            .filter(|v| v["paths"].is_object() && v["openapi"].is_string())
        {
            // Archived designs are discovery evidence only. When both exist,
            // evaluate the published site contract, not its retired predecessor.
            if spec["x-tascloud-deployment-status"] == "historical_design_not_verified"
                && probed.iter().any(|other| {
                    other.fact.url == format!("{origin}/public-site-api.openapi.json")
                        && other.fact.status == 200
                        && other
                            .json
                            .as_ref()
                            .is_some_and(|v| v["paths"].is_object() && v["openapi"].is_string())
                })
            {
                continue;
            }
            contract_issues.extend(super::contracts::issues(spec));
            if !p.has_budget {
                contract_issues.insert("AGENT_RATE_LIMIT_REVIEW");
            }
        }
    }
    WellKnownSweep {
        contract_issues,
        facts: probed.into_iter().map(|p| p.fact).collect(),
        rsl_licence,
        manifest,
    }
}

/// Reads the manifest fields from a probed JSON body. Fields absent from the JSON are `None`.
fn manifest_fact(probed: &Probed) -> ManifestFact {
    let text = |key: &str| {
        probed
            .json
            .as_ref()
            .and_then(|j| j.get(key))
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    // Each icon's `sizes` and `purpose`, when it is a string. Icons without one are skipped.
    let icon_field = |field: &str| -> Vec<String> {
        probed
            .json
            .as_ref()
            .and_then(|j| j.get("icons"))
            .and_then(|v| v.as_array())
            .map(|icons| {
                icons
                    .iter()
                    .filter_map(|icon| icon.get(field).and_then(|v| v.as_str()))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let answered = (200..300).contains(&probed.fact.status);
    ManifestFact {
        url: probed.fact.url.clone(),
        status: probed.fact.status,
        name: text("name"),
        short_name: text("short_name"),
        icons: probed
            .json
            .as_ref()
            .and_then(|j| j.get("icons"))
            .and_then(|v| v.as_array())
            .map_or(0, Vec::len),
        start_url: text("start_url"),
        display: text("display"),
        content_type: probed.fact.content_type.clone(),
        icon_sizes: icon_field("sizes"),
        icon_purposes: icon_field("purpose"),
        theme_color: text("theme_color"),
        background_color: text("background_color"),
        parse_error: (answered && probed.json.is_none()).then(|| {
            format!(
                "body is not valid JSON, or is over 1 MiB ({} bytes)",
                probed.fact.bytes
            )
        }),
    }
}

/// The start URL with its path upper-cased, and with `utm_source` appended. Neither follows a
/// redirect, so the status and `Location` are the first response's.
pub(super) fn url_shapes(
    cx: &ProbeCx<'_>,
    budget: &mut Budget,
    start_html: &str,
) -> Vec<UrlShapeFact> {
    let mut out = Vec::new();
    let Ok(base) = url::Url::parse(cx.start) else {
        return out;
    };
    let upper = base.path().to_uppercase();
    if upper != base.path() {
        let mut shaped = base.clone();
        shaped.set_path(&upper);
        out.push(shape_without_redirect(
            cx,
            budget,
            "uppercase_path",
            shaped.to_string(),
        ));
    }
    let mut with_utm = base.clone();
    with_utm.query_pairs_mut().append_pair("utm_source", "x");
    out.push(shape_without_redirect(
        cx,
        budget,
        "utm_query",
        with_utm.to_string(),
    ));

    if let Some(href) = href_for_rel(&start_tags(start_html, "link"), "amphtml") {
        let amp_url = resolve(cx.start, &href);
        if is_http(&amp_url) {
            out.push(amp_twin(cx, budget, &amp_url));
        }
    }
    out
}

fn shape_without_redirect(
    cx: &ProbeCx<'_>,
    budget: &mut Budget,
    probe: &str,
    url: String,
) -> UrlShapeFact {
    match get(cx, budget, &url, &options(false, TIMEOUT_MS)) {
        Ok(resp) => UrlShapeFact {
            probe: probe.to_string(),
            status: resp.status,
            location: header(&resp.headers, "location"),
            canonical: None,
            amp_marker: None,
            url,
            error: None,
        },
        Err(e) => UrlShapeFact {
            probe: probe.to_string(),
            url,
            status: 0,
            location: None,
            canonical: None,
            amp_marker: None,
            error: Some(e),
        },
    }
}

fn amp_twin(cx: &ProbeCx<'_>, budget: &mut Budget, url: &str) -> UrlShapeFact {
    match get(cx, budget, url, &options(true, TIMEOUT_MS)) {
        Ok(resp) => {
            let html = String::from_utf8_lossy(&resp.body);
            let body = analyse_body(url, &html);
            UrlShapeFact {
                probe: "amp_twin".to_string(),
                url: url.to_string(),
                status: resp.status,
                location: header(&resp.headers, "location"),
                canonical: body.canonical,
                amp_marker: Some(has_amp_marker(&html)),
                error: None,
            }
        }
        Err(e) => UrlShapeFact {
            probe: "amp_twin".to_string(),
            url: url.to_string(),
            status: 0,
            location: None,
            canonical: None,
            amp_marker: None,
            error: Some(e),
        },
    }
}

/// One read-only GET with no credentials and redirects not followed. The body prefix is the first
/// `prefix_bytes` bytes, cut back to a character boundary.
pub(super) fn probe_get(
    cx: &ProbeCx<'_>,
    budget: &mut Budget,
    probe: &'static str,
    url: String,
    prefix_bytes: usize,
) -> ApiProbeFact {
    match get(cx, budget, &url, &options(false, TIMEOUT_MS)) {
        Ok(resp) => {
            let shown = &resp.body[..resp.body.len().min(prefix_bytes.max(1) * 4)];
            ApiProbeFact {
                probe,
                url,
                status: resp.status,
                content_type: header(&resp.headers, "content-type"),
                body_prefix: prefix(&String::from_utf8_lossy(shown), prefix_bytes),
                looks_like_json: parses_as_json(&resp.body),
                error: None,
            }
        }
        Err(e) => ApiProbeFact {
            probe,
            url,
            status: 0,
            content_type: None,
            body_prefix: String::new(),
            looks_like_json: false,
            error: Some(e),
        },
    }
}

/// The read-only API exposure probes under the origin. GET only, redirects not followed, no
/// credentials. Each GraphQL path gets the typename, introspection and GET-mutation queries.
pub(super) fn api_probes(cx: &ProbeCx<'_>, budget: &mut Budget) -> Vec<ApiProbeFact> {
    let origin = cx.origin.trim_end_matches('/');
    let mut out = Vec::new();
    for path in GRAPHQL_PATHS {
        let queries: [(&'static str, &str); 3] = [
            ("graphql-typename", TYPENAME_QUERY),
            ("graphql-introspection", INTROSPECTION_QUERY),
            ("graphql-get-mutation", MUTATION_QUERY),
        ];
        for (probe, query) in queries {
            let url = format!("{origin}{path}?query={query}");
            out.push(probe_get(cx, budget, probe, url, API_PREFIX));
        }
    }
    for path in API_PATHS {
        let url = format!("{origin}{path}");
        out.push(probe_get(cx, budget, "path", url, API_PREFIX));
    }
    out
}

/// The archive's closest snapshot to the start URL: whether one exists, and its timestamp when
/// it does. Both are `None` when the lookup fails or does not answer with JSON.
pub(super) fn wayback(cx: &ProbeCx<'_>, budget: &mut Budget) -> (Option<bool>, Option<String>) {
    let query: String = url::form_urlencoded::byte_serialize(cx.start.as_bytes()).collect();
    let url = format!("https://archive.org/wayback/available?url={query}");
    let Ok(resp) = get(cx, budget, &url, &options(true, WAYBACK_TIMEOUT_MS)) else {
        return (None, None);
    };
    if resp.status != 200 {
        return (None, None);
    }
    let Some(json) = parse_json(&resp.body) else {
        return (None, None);
    };
    let closest = json.pointer("/archived_snapshots/closest");
    let available = closest
        .and_then(|c| c.get("available"))
        .and_then(|a| a.as_bool())
        .unwrap_or(false);
    let timestamp = closest
        .filter(|_| available)
        .and_then(|c| c.get("timestamp"))
        .and_then(|t| t.as_str())
        .map(str::to_string);
    (Some(available), timestamp)
}

/// Most crawled pages whose advertised Markdown twin the collector fetches.
const MAX_TWINS: usize = 20;
/// Most DoH requests one collection spends on the `_agents` records.
const DNS_BUDGET: usize = 16;
/// Most alias hops followed per entry point.
const MAX_DNS_ALIASES: usize = 4;

/// The Markdown twin a page advertises: the href of a `rel=alternate type=text/markdown` link,
/// or of a `Link` response header naming a Markdown alternate. None when the page names none.
fn advertised_twin_href(html: &str, headers: &[(String, String)]) -> Option<String> {
    for attrs in start_tags(html, "link") {
        let rel_ok = attr(&attrs, "rel").is_some_and(|r| {
            r.split_whitespace()
                .any(|t| t.eq_ignore_ascii_case("alternate"))
        });
        let type_ok =
            attr(&attrs, "type").is_some_and(|t| t.to_ascii_lowercase().contains("markdown"));
        if rel_ok && type_ok {
            if let Some(href) = attr(&attrs, "href") {
                return Some(href.to_string());
            }
        }
    }
    header(headers, "link").and_then(|l| {
        // `Link: <target>; rel="alternate"; type="text/markdown"`, possibly several.
        l.split(',').find_map(|part| {
            let part = part.trim();
            let target = part.split(';').next()?.trim();
            let target = target.strip_prefix('<')?.strip_suffix('>')?;
            let lower = part.to_ascii_lowercase();
            (lower.contains("alternate") && lower.contains("text/markdown"))
                .then(|| target.to_string())
        })
    })
}

/// Fetches the advertised Markdown twin of every OK crawled page that advertises one, deduped
/// and capped. A twin the origin does not serve is a fact like any other: the rules judge it.
pub(super) fn advertised_twins(
    cx: &ProbeCx<'_>,
    budget: &mut Budget,
    pages: &[CrawledPage],
) -> Vec<TwinFact> {
    let mut out: Vec<TwinFact> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for page in pages {
        if out.len() >= MAX_TWINS {
            break;
        }
        if !(200..300).contains(&page.status) {
            continue;
        }
        let href = match advertised_twin_href(&page.html, &page.headers) {
            Some(href) => href,
            None => continue,
        };
        let target = resolve(&page.url, &href);
        if !(target.starts_with("http://") || target.starts_with("https://"))
            || !seen.insert(target.clone())
        {
            continue;
        }
        let probed = probe_resource(cx, budget, &target);
        out.push(TwinFact {
            page_url: page.url.clone(),
            target_url: target,
            status: probed.fact.status,
            content_type: probed.fact.content_type,
            bytes: probed.fact.bytes,
            body_prefix: probed.fact.body_prefix,
            error: probed.fact.error,
        });
    }
    out
}

/// Fetches the authorization-server metadata of the OAuth issuer the origin's protected-resource
/// metadata names, wherever that issuer lives. The upstream shape of this check is same-origin
/// only, which would report a correctly deployed cross-origin issuer (the common shape) as
/// missing; resolving the issuer across origins is the reimplementation's correction.
pub(super) fn issuer_metadata(
    cx: &ProbeCx<'_>,
    budget: &mut Budget,
    well_known: &[WellKnownFact],
) -> Option<IssuerMetaFact> {
    let prm = well_known.iter().find(|f| {
        f.url.ends_with("/.well-known/oauth-protected-resource")
            && f.error.is_none()
            && (200..300).contains(&f.status)
            && f.parses_as_json
    })?;
    let value: serde_json::Value = serde_json::from_str(&prm.body_prefix).ok()?;
    let issuer = value
        .get("authorization_servers")?
        .as_array()?
        .iter()
        .filter_map(|v| v.as_str())
        .map(str::trim)
        .find(|s| s.starts_with("https://"))?
        .trim_end_matches('/')
        .to_string();
    let url = format!("{issuer}/.well-known/oauth-authorization-server");
    let mut probed = probe_resource(cx, budget, &url);
    // RFC 8414 names the OAuth metadata path; many issuers publish the same document only at the
    // OIDC discovery path. A definitive 404/410 at the OAuth path is not yet an unresolved
    // issuer: try the OIDC path before judging, and record which URL answered.
    if matches!(probed.fact.status, 404 | 410) && probed.fact.error.is_none() {
        let oidc = format!("{issuer}/.well-known/openid-configuration");
        let fallback = probe_resource(cx, budget, &oidc);
        if fallback.fact.error.is_none() && (200..300).contains(&fallback.fact.status) {
            probed = fallback;
        }
    }
    let issuer_matches = probed
        .json
        .as_ref()
        .and_then(|v| v.get("issuer"))
        .and_then(|v| v.as_str())
        .map(|claimed| claimed.trim_end_matches('/').eq_ignore_ascii_case(&issuer));
    Some(IssuerMetaFact {
        issuer_url: issuer,
        metadata: probed.fact,
        issuer_matches,
    })
}

/// Whether the origin's host is a public name the `_agents` records apply to: a dotted domain
/// that is not an IP literal and not a reserved or fixture name. Returns the lowercase name.
fn dns_applicable(origin: &str) -> Option<String> {
    let url = url::Url::parse(origin).ok()?;
    match url.host()? {
        url::Host::Domain(domain) => {
            let domain = domain.to_ascii_lowercase();
            let reserved = [
                ".test",
                ".invalid",
                ".localhost",
                ".local",
                ".example",
                ".lan",
                ".internal",
            ]
            .iter()
            .any(|suffix| domain.ends_with(suffix));
            (!reserved && domain.contains('.')).then_some(domain)
        }
        _ => None,
    }
}

/// One resolver's view of the `_agents` records: the service records found and whether the
/// lookup stopped early.
struct DnsView {
    records: Vec<SvcbRecord>,
    notes: Vec<String>,
    failed: bool,
}

/// Asks one DoH resolver for one name. Returns the response code and the RDATA strings of the
/// asked type. None when the request failed or the answer is not DoH JSON.
fn doh_query(
    cx: &ProbeCx<'_>,
    budget: &mut Budget,
    spent: &mut usize,
    base: &str,
    name: &str,
    rdata_type: u16,
) -> Option<(i64, Vec<String>)> {
    if *spent >= DNS_BUDGET || !budget.take() {
        return None;
    }
    *spent += 1;
    let url = format!("{base}?name={name}&type={rdata_type}");
    let mut opts = options(true, TIMEOUT_MS);
    opts.extra_headers = Some(vec![(
        "Accept".to_string(),
        "application/dns-json".to_string(),
    )]);
    let resp = get(cx, budget, &url, &opts).ok()?;
    if resp.status != 200 {
        return None;
    }
    let body = String::from_utf8_lossy(&resp.body);
    super::dns::parse_doh_json(&body, name, rdata_type)
}

/// Reads one resolver's view of the four `_agents` entry points of `host`: follows alias chains
/// and reads each service owner's TXT hints.
fn dns_view(
    cx: &ProbeCx<'_>,
    budget: &mut Budget,
    spent: &mut usize,
    host: &str,
    base: &str,
) -> DnsView {
    let mut view = DnsView {
        records: Vec::new(),
        notes: Vec::new(),
        failed: false,
    };
    for entry in super::dns::ENTRY_POINTS {
        let mut owner = format!("{entry}._agents.{host}");
        for _hop in 0..=MAX_DNS_ALIASES {
            let Some((status, data)) =
                doh_query(cx, budget, spent, base, &owner, super::dns::SVCB_TYPE)
            else {
                view.failed = true;
                view.notes
                    .push(format!("{owner}: the resolver could not be asked"));
                break;
            };
            let records: Vec<(u16, String, Vec<String>, Option<u16>)> =
                if status == super::dns::NXDOMAIN {
                    Vec::new()
                } else {
                    data.iter()
                        .filter_map(|d| super::dns::parse_svcb(d))
                        .collect()
                };
            if records.is_empty() {
                if view.records.iter().any(|r| r.entry_point == entry) {
                    view.notes.push(format!(
                        "{owner}: an alias points at a name with no SVCB record"
                    ));
                }
                break;
            }
            let service: Vec<_> = records.iter().filter(|(p, ..)| *p != 0).collect();
            if !service.is_empty() {
                let mut hints = std::collections::BTreeMap::new();
                if let Some((_, txt)) =
                    doh_query(cx, budget, spent, base, &owner, super::dns::TXT_TYPE)
                {
                    for t in &txt {
                        if let Some((k, v)) = super::dns::parse_txt(t).split_once('=') {
                            hints.insert(k.to_ascii_lowercase(), v.to_string());
                        }
                    }
                }
                for (priority, target, alpn, port) in service {
                    view.records.push(SvcbRecord {
                        entry_point: entry.to_string(),
                        owner: owner.clone(),
                        priority: *priority,
                        target: target.clone(),
                        alpn: alpn.clone(),
                        port: *port,
                        hints: hints.clone(),
                    });
                }
                break;
            }
            let alias = &records[0];
            if alias.1.is_empty() {
                view.notes
                    .push(format!("{owner}: an alias record names no target"));
                break;
            }
            owner = alias.1.clone();
            if _hop == MAX_DNS_ALIASES {
                view.notes.push(format!("{entry}: too many alias hops"));
            }
        }
    }
    view
}

/// Asks the `_agents` SVCB records of the origin host at the public DoH resolvers. None when the
/// origin has no applicable name (an IP address or a reserved name): the records were never
/// asked for, which is the honest reading a fixture origin gets.
pub(super) fn agent_dns(cx: &ProbeCx<'_>, budget: &mut Budget) -> Option<AgentDnsFacts> {
    let host = dns_applicable(cx.origin)?;
    let mut spent = 0usize;
    let mut views: Vec<DnsView> = Vec::new();
    for (_, base) in super::dns::RESOLVERS {
        views.push(dns_view(cx, budget, &mut spent, &host, base));
    }
    let mut notes: Vec<String> = Vec::new();
    let mut facts = AgentDnsFacts {
        host: host.clone(),
        ..Default::default()
    };
    let (first, second) = match views.len() {
        2 => (&views[0], &views[1]),
        _ => return None,
    };
    let source = if first.failed && !second.failed {
        second
    } else {
        first
    };
    facts.records = source.records.clone();
    notes.extend(source.notes.iter().cloned());
    if first.failed && second.failed {
        facts.error = Some("no public resolver answered".to_string());
        notes.push("neither resolver answered".to_string());
        facts.notes = notes;
        return Some(facts);
    }
    if !first.failed && !second.failed {
        let signature = |r: &SvcbRecord| {
            (
                r.entry_point.clone(),
                r.owner.clone(),
                r.priority,
                r.target.clone(),
                r.alpn.clone(),
                r.port,
            )
        };
        let a: Vec<_> = first.records.iter().map(signature).collect();
        let b: Vec<_> = second.records.iter().map(signature).collect();
        let agree = a == b;
        facts.resolvers_agree = Some(agree);
        if !agree {
            notes.push("the two resolvers do not give the same records".to_string());
        }
    }
    if spent >= DNS_BUDGET {
        facts.error = Some("the request budget for the DNS records was reached".to_string());
    }
    facts.notes = notes;
    Some(facts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subresources_are_resolved_deduplicated_and_capped() {
        let html = r#"<link rel="stylesheet" href="/a.css"><link rel="stylesheet" href="/a.css">
            <script src="/app.js"></script><script src="https://cdn.example.test/x.js"></script>
            <script>inline()</script>"#;
        let found = text_subresources("https://site.test/page", html);
        assert_eq!(
            found,
            vec![
                ("https://site.test/a.css".to_string(), "stylesheet"),
                ("https://site.test/app.js".to_string(), "script"),
                ("https://cdn.example.test/x.js".to_string(), "script"),
            ]
        );
        let many: String = (0..30)
            .map(|i| format!(r#"<script src="/s{i}.js"></script>"#))
            .collect();
        assert_eq!(
            text_subresources("https://site.test/", &many).len(),
            MAX_TEXT_SUBRESOURCES
        );
    }

    #[test]
    fn markdown_twins_cover_both_shapes() {
        assert_eq!(
            markdown_twins("https://site.test/"),
            vec!["https://site.test/index.md"]
        );
        assert_eq!(
            markdown_twins("https://site.test/blog/post?x=1"),
            vec![
                "https://site.test/blog/post.md",
                "https://site.test/blog/post/index.md"
            ]
        );
    }

    #[test]
    fn well_known_sweep_probes_ard_json() {
        assert!(WELL_KNOWN_PATHS.contains(&"/.well-known/ard.json"));
        for path in [
            "/.well-known/ai-catalog.json",
            "/.well-known/oauth-protected-resource",
            "/.well-known/oauth-authorization-server",
            "/auth.md",
            "/public-site-api.openapi.json",
        ] {
            assert!(WELL_KNOWN_PATHS.contains(&path), "{path}");
        }
        assert_eq!(WELL_KNOWN_PATHS.len(), 30);
    }

    #[test]
    fn agent_discovery_surfaces_are_probed() {
        for path in [
            "/.well-known/mcp/server-card.json",
            "/.well-known/agent-skills/index.json",
            "/.well-known/agent-readiness.json",
            "/.well-known/search?q=about",
        ] {
            assert!(WELL_KNOWN_PATHS.contains(&path), "{path}");
        }
    }

    #[test]
    fn license_line_is_read_from_robots() {
        let robots = "User-agent: *\nDisallow: /x\nLicense: https://site.test/rsl.xml\n";
        assert_eq!(
            robots_license(robots, "https://site.test/"),
            Some("https://site.test/rsl.xml".to_string())
        );
        assert_eq!(
            robots_license("User-agent: *\n", "https://site.test/"),
            None
        );
    }
}
