//! The individual network probes. Each one takes the shared `Budget`, makes its requests through
//! `cx.backend` (see `request::get`), and returns facts with no judgement attached.

use super::html::{attr, has_amp_marker, href_for_rel, start_tags};
use super::request::{
    analyse_body, get, header, keep_headers, options, parse_json, parses_as_json, prefix, Budget,
    TIMEOUT_MS, WAYBACK_TIMEOUT_MS,
};
use super::{
    ApiProbeFact, CompressionFact, ManifestFact, UaVariantFact, UrlShapeFact, WellKnownFact,
};
use crate::html_extract::resolve;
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
pub(super) const WELL_KNOWN_PATHS: [&str; 25] = [
    "/.well-known/security.txt",
    "/security.txt",
    "/.well-known/ai-plugin.json",
    "/.well-known/agent.json",
    "/.well-known/agent-card.json",
    "/.well-known/agents.json",
    "/.well-known/ard.json",
    "/.well-known/ai-catalog.json",
    "/.well-known/oauth-protected-resource",
    "/.well-known/oauth-authorization-server",
    "/.well-known/mcp.json",
    "/.well-known/api-catalog",
    "/.well-known/openid-configuration",
    "/.well-known/change-password",
    "/openapi.json",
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

    WellKnownSweep {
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
        ] {
            assert!(WELL_KNOWN_PATHS.contains(&path), "{path}");
        }
        assert_eq!(WELL_KNOWN_PATHS.len(), 25);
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
