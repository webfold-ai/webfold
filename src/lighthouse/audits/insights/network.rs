//! The network insights: cache lifetimes, the main document's request, HTTP versions, render-blocking
//! requests and the chains of critical requests. Models: `CacheTTL` and `Cache.js`,
//! `DocumentLatency.js`, `ModernHTTP.js`, `RenderBlocking.js`, `NetworkDependencyTree.js`.

use serde_json::{json, Value};

use super::common::{
    checklist, lantern_change, lantern_savings, list_gap, main_document, run_insight, Category,
    Insight, Spec, State, Verdict,
};
use crate::lighthouse::artifacts::{NetworkRequest, Priority, ResourceType};
use crate::lighthouse::audits::best_practices::common::table;
use crate::lighthouse::lantern::WhatIf;
use crate::lighthouse::{AuditCx, AuditResult};

/// Schemes whose responses are never fetched over the network (`NON_NETWORK_SCHEMES`).
const NON_NETWORK_SCHEMES: &[&str] = &[
    "blob",
    "data",
    "intent",
    "file",
    "filesystem",
    "chrome-extension",
];
/// Status codes whose responses a cache may keep (`CACHEABLE_STATUS_CODES`).
const CACHEABLE_STATUS_CODES: &[u16] = &[200, 203, 206];
/// Hours at each decile of resource age, for the hit probability (`RESOURCE_AGE_IN_HOURS_DECILES`).
const AGE_DECILES_HOURS: [f64; 12] = [
    0.0,
    0.2,
    1.0,
    3.0,
    8.0,
    12.0,
    24.0,
    48.0,
    72.0,
    168.0,
    8760.0,
    f64::INFINITY,
];
/// A resource whose hit probability is above this is not worth flagging.
const CACHE_IGNORE_HIT_PROBABILITY: f64 = 0.925;
/// Lifetimes of thirty days or more are long enough to leave alone.
const CACHE_LONG_LIFETIME_DAYS: f64 = 30.0;

// --- Cache lifetimes -------------------------------------------------------------------------------

const CACHE: Spec = Spec {
    id: "cache-insight",
    title: "Cache lifetimes of static files",
    description:
        "Static files that the browser can reuse for longer skip the network on repeat visits.",
    category: Category::All,
    key: None,
};

pub(super) fn cache_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&CACHE, cx, judge_cache)
}

/// A cacheable request that the cache policy does not serve well enough.
struct CacheEntry {
    index: usize,
    ttl_seconds: f64,
    transfer: u64,
    decoded: u64,
    wasted: f64,
}

fn judge_cache(cx: &AuditCx<'_>) -> Verdict {
    let requests = &cx.artifacts.network_requests;
    if let Some(v) = list_gap(cx, requests, "network") {
        return v;
    }
    let now_seconds = now_unix_seconds();
    let mut entries = Vec::new();
    for (index, request) in requests.iter().enumerate() {
        if !is_cacheable(request) {
            continue;
        }
        if request.response_headers.is_empty() {
            return Verdict::Error(format!(
                "response headers of {} were not gathered",
                request.url
            ));
        }
        let headers = combined_headers(&request.response_headers);
        let directives = parse_cache_control(header(&headers, "cache-control"));
        if caching_disabled(&headers, &directives) {
            continue;
        }
        let Some(ttl) = lifetime_seconds(&headers, &directives, now_seconds) else {
            // No lifetime at all: the cache keeps nothing, so the whole transfer is wasted.
            entries.push(entry(index, request, 0.0));
            continue;
        };
        if !ttl.is_finite() || ttl <= 0.0 {
            continue;
        }
        if ttl / 86_400.0 >= CACHE_LONG_LIFETIME_DAYS {
            continue;
        }
        let hit = hit_probability(ttl);
        if hit > CACHE_IGNORE_HIT_PROBABILITY {
            continue;
        }
        entries.push(entry(index, request, ttl));
    }
    entries.sort_by(|a, b| {
        b.decoded
            .cmp(&a.decoded)
            .then(a.ttl_seconds.total_cmp(&b.ttl_seconds))
    });
    let total: f64 = entries.iter().map(|e| e.wasted).sum();
    let items: Vec<Value> = entries
        .iter()
        .map(|e| {
            json!({
                "url": requests[e.index].url,
                "cacheLifetimeMs": e.ttl_seconds * 1000.0,
                "totalBytes": e.transfer,
            })
        })
        .collect();
    let wasted: Vec<(usize, u64)> = entries
        .iter()
        .map(|e| (e.index, e.wasted.round() as u64))
        .collect();
    let state = if entries.is_empty() {
        State::Pass
    } else {
        State::Fail
    };
    Verdict::Judged(Insight {
        state,
        savings: Some(lantern_savings(cx, wasted)),
        wasted_bytes: Some(total),
        numeric: None,
        details: table(
            &[
                ("url", "url", "URL"),
                ("cacheLifetimeMs", "ms", "Cache lifetime"),
                ("totalBytes", "bytes", "Transfer size"),
            ],
            items,
        ),
        warnings: Vec::new(),
        modelled: true,
    })
}

fn entry(index: usize, request: &NetworkRequest, ttl_seconds: f64) -> CacheEntry {
    let transfer = request.transfer_size;
    let hit = hit_probability(ttl_seconds);
    CacheEntry {
        index,
        ttl_seconds,
        transfer,
        decoded: request.resource_size,
        wasted: (1.0 - hit) * transfer as f64,
    }
}

fn is_cacheable(request: &NetworkRequest) -> bool {
    let scheme = request.url.split(':').next().unwrap_or("");
    if NON_NETWORK_SCHEMES
        .iter()
        .any(|s| s.eq_ignore_ascii_case(scheme))
    {
        return false;
    }
    CACHEABLE_STATUS_CODES.contains(&request.status)
        && matches!(
            request.resource_type,
            ResourceType::Font
                | ResourceType::Image
                | ResourceType::Media
                | ResourceType::Script
                | ResourceType::Stylesheet
        )
}

/// The Cache-Control directives the policy checks read.
#[derive(Debug, Default, PartialEq)]
struct Directives {
    max_age: Option<f64>,
    no_cache: bool,
    no_store: bool,
    must_revalidate: bool,
    private: bool,
}

/// `Helpers.Network.parseCacheControl`: `max-age` parsed as JavaScript's `parseInt` does, and the
/// flag directives by name.
fn parse_cache_control(value: Option<&str>) -> Directives {
    let mut out = Directives::default();
    let Some(value) = value else {
        return out;
    };
    for directive in value.split(',').map(str::trim) {
        let mut parts = directive.splitn(2, '=').map(str::trim);
        let key = parts.next().unwrap_or("");
        let arg = parts.next();
        match key {
            "max-age" => {
                if let Some(seconds) = arg.and_then(js_parse_int) {
                    out.max_age = Some(seconds);
                }
            }
            "no-cache" => out.no_cache = true,
            "no-store" => out.no_store = true,
            "must-revalidate" => out.must_revalidate = true,
            "private" => out.private = true,
            _ => {}
        }
    }
    out
}

/// The leading integer of `text`, as `parseInt(text, 10)` reads it; `None` when there is none.
fn js_parse_int(text: &str) -> Option<f64> {
    let trimmed = text.trim_start();
    let bytes = trimmed.as_bytes();
    let mut end = usize::from(bytes.first() == Some(&b'-') || bytes.first() == Some(&b'+'));
    let digits_start = end;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    if end == digits_start {
        return None;
    }
    trimmed[..end].parse::<f64>().ok()
}

/// Header names lower-cased, with repeated values joined by `, ` as `getCombinedHeaders` does.
fn combined_headers(headers: &[(String, String)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, value) in headers {
        let name = name.to_ascii_lowercase();
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some((_, existing)) => {
                existing.push_str(", ");
                existing.push_str(value);
            }
            None => out.push((name, value.clone())),
        }
    }
    out
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

/// `cachingDisabled`: the response may not be stored, or must be checked on every use.
fn caching_disabled(headers: &[(String, String)], directives: &Directives) -> bool {
    let cache_control = header(headers, "cache-control");
    let pragma = header(headers, "pragma");
    if cache_control.is_none() && pragma.is_some_and(|p| p.contains("no-cache")) {
        return true;
    }
    directives.must_revalidate || directives.no_cache || directives.no_store || directives.private
}

/// `computeCacheLifetimeInSeconds`: `max-age`, else the `Expires` date measured from now, else
/// `None`. An `Expires` that does not parse is a lifetime of 0.
fn lifetime_seconds(
    headers: &[(String, String)],
    directives: &Directives,
    now_seconds: f64,
) -> Option<f64> {
    if let Some(max_age) = directives.max_age {
        return Some(max_age);
    }
    let expires = header(headers, "expires")?;
    let parsed = chrono::DateTime::parse_from_rfc2822(expires).ok();
    match parsed {
        Some(date) => Some((date.timestamp() as f64 - now_seconds).ceil()),
        None => Some(0.0),
    }
}

fn now_unix_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// The share of a resource's age at which a cache would hit it (`getCacheHitProbability`): linear
/// interpolation between the deciles of the age distribution.
fn hit_probability(max_age_seconds: f64) -> f64 {
    let hours = max_age_seconds / 3600.0;
    let Some(upper) = AGE_DECILES_HOURS.iter().position(|d| *d >= hours) else {
        return 1.0;
    };
    if upper == AGE_DECILES_HOURS.len() - 1 {
        return 1.0;
    }
    if upper == 0 {
        return 0.0;
    }
    let (x0, x1) = (AGE_DECILES_HOURS[upper - 1], AGE_DECILES_HOURS[upper]);
    let (y0, y1) = ((upper - 1) as f64 / 10.0, upper as f64 / 10.0);
    y0 + (hours - x0) * (y1 - y0) / (x1 - x0)
}

// --- Main document request -------------------------------------------------------------------------

const DOCUMENT: Spec = Spec {
    id: "document-latency-insight",
    title: "Main document request",
    description:
        "The first request should avoid redirects, get a quick answer and arrive compressed.",
    category: Category::All,
    key: Some("FCP"),
};

pub(super) fn document_latency_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&DOCUMENT, cx, judge_document_latency)
}

/// Server response slower than this fails the check.
const SERVER_TOO_SLOW_MS: f64 = 600.0;
/// The response time a fast server reaches; savings are measured down to it.
const SERVER_TARGET_MS: f64 = 100.0;
/// Compression savings below this are not worth a finding.
const COMPRESSION_IGNORE_BYTES: f64 = 1400.0;

fn judge_document_latency(cx: &AuditCx<'_>) -> Verdict {
    let requests = &cx.artifacts.network_requests;
    if let Some(v) = list_gap(cx, requests, "network") {
        return v;
    }
    let Some(doc_index) = main_document(cx) else {
        return Verdict::Error("the main document request was not gathered".to_string());
    };
    let doc = &requests[doc_index];
    let Some(response_ms) = doc.server_response_ms else {
        return Verdict::Error(
            "the server response time of the main document was not gathered".to_string(),
        );
    };
    let server_ms = (response_ms + 0.5).floor();
    let too_slow = server_ms > SERVER_TOO_SLOW_MS;
    let redirect_ms = redirect_time_ms(requests, doc_index);
    let mut overall = if too_slow {
        (server_ms - SERVER_TARGET_MS).max(0.0)
    } else {
        0.0
    };
    overall += redirect_ms;
    let no_redirects = redirect_ms == 0.0;
    let uncompressed = uncompressed_bytes(doc);
    let uses_compression = uncompressed == 0.0;
    let fast = !too_slow;
    let state = if no_redirects && fast && uses_compression {
        State::Pass
    } else {
        State::Fail
    };
    let mut details = checklist(&[
        ("noRedirects", "Avoids redirects", no_redirects),
        ("serverResponseIsFast", "Server answers quickly", fast),
        ("usesCompression", "Text is compressed", uses_compression),
    ]);
    details["debugData"] = json!({
        "type": "debugdata",
        "serverResponseTimeMs": server_ms,
        "redirectDurationMs": redirect_ms,
        "uncompressedResponseBytes": uncompressed,
    });
    Verdict::Judged(Insight {
        state,
        savings: Some(vec![("FCP", overall), ("LCP", overall)]),
        wasted_bytes: Some(uncompressed),
        numeric: None,
        details,
        warnings: Vec::new(),
        modelled: false,
    })
}

/// The time the redirects before the main document took: from the first request of the chain to
/// the request that finally fetched the document.
fn redirect_time_ms(requests: &[NetworkRequest], doc_index: usize) -> f64 {
    let mut head = doc_index;
    for _ in 0..requests.len() {
        let Some(previous) = requests
            .iter()
            .position(|r| r.redirect_destination == Some(head))
        else {
            break;
        };
        head = previous;
    }
    if head == doc_index {
        return 0.0;
    }
    (requests[doc_index].start_ms - requests[head].start_ms)
        .round()
        .max(0.0)
}

/// Bytes a text response would save if compressed (`getCompressionSavings`); 0 when it is already
/// compressed or the saving is too small.
fn uncompressed_bytes(doc: &NetworkRequest) -> f64 {
    if is_compressed(&doc.response_headers) {
        return 0.0;
    }
    let size = doc.resource_size as f64;
    let ratio = match doc.mime_type.as_deref().unwrap_or("") {
        "text/css" => 0.8,
        "text/html" | "text/javascript" => 0.67,
        "text/plain"
        | "text/xml"
        | "text/x-component"
        | "application/javascript"
        | "application/json"
        | "application/manifest+json"
        | "application/vnd.api+json"
        | "application/xml"
        | "application/xhtml+xml"
        | "application/rss+xml"
        | "application/atom+xml"
        | "application/vnd.ms-fontobject"
        | "application/x-font-ttf"
        | "application/x-font-opentype"
        | "application/x-font-truetype"
        | "image/svg+xml"
        | "image/x-icon"
        | "image/vnd.microsoft.icon"
        | "font/ttf"
        | "font/eot"
        | "font/otf"
        | "font/opentype" => 0.5,
        _ => return 0.0,
    };
    let saving = (size * ratio + 0.5).floor();
    if saving < COMPRESSION_IGNORE_BYTES {
        0.0
    } else {
        saving
    }
}

/// Whether the response carries a compression coding (`isRequestCompressed`).
pub(super) fn is_compressed(headers: &[(String, String)]) -> bool {
    const NAMES: [&str; 3] = [
        "content-encoding",
        "x-content-encoding-over-network",
        "x-original-content-encoding",
    ];
    const CODINGS: [&str; 4] = ["gzip", "br", "deflate", "zstd"];
    headers.iter().any(|(name, value)| {
        NAMES.iter().any(|n| name.eq_ignore_ascii_case(n)) && CODINGS.contains(&value.as_str())
    })
}

// --- Render-blocking requests ----------------------------------------------------------------------

const RENDER_BLOCKING: Spec = Spec {
    id: "render-blocking-insight",
    title: "Render-blocking requests",
    description: "Requests that hold back the first paint until they finish. Deferring them can bring content earlier.",
    category: Category::Lcp,
    key: Some("FCP"),
};

pub(super) fn render_blocking_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&RENDER_BLOCKING, cx, judge_render_blocking)
}

/// A blocking request that took at least this long can be worth deferring.
const RENDER_BLOCKING_MIN_MS: f64 = 50.0;

fn judge_render_blocking(cx: &AuditCx<'_>) -> Verdict {
    let requests = &cx.artifacts.network_requests;
    if let Some(v) = list_gap(cx, requests, "network") {
        return v;
    }
    let Some(first_paint) = cx.artifacts.observed.fcp_ms else {
        return Verdict::Error("the first paint was not observed".to_string());
    };
    // The model compares against the first paint; the observed first contentful paint is the
    // nearest figure webfold holds, and it is never earlier than the first paint.
    let mut blocking: Vec<(usize, f64)> = requests
        .iter()
        .enumerate()
        .filter(|(_, r)| r.render_blocking && r.end_ms <= first_paint)
        .map(|(i, r)| (i, (r.end_ms - r.start_ms + 0.5).floor()))
        .collect();
    blocking.sort_by(|a, b| b.1.total_cmp(&a.1));
    let deferred: Vec<usize> = blocking
        .iter()
        .filter(|(_, ms)| *ms >= RENDER_BLOCKING_MIN_MS)
        .map(|(i, _)| *i)
        .collect();
    let simulated = lantern_change(
        cx,
        WhatIf {
            deferred: deferred.clone(),
            ..WhatIf::default()
        },
    );
    let has_image_lcp = cx
        .artifacts
        .trace_elements
        .lcp
        .as_ref()
        .is_some_and(|lcp| lcp.kind == "image");
    // The LCP saving is the FCP saving (the model's rule), unless the LCP is an image.
    let fcp = simulated
        .iter()
        .find(|(k, _)| *k == "FCP")
        .map_or(0.0, |(_, v)| *v);
    let lcp = if deferred.is_empty() || has_image_lcp {
        0.0
    } else {
        fcp
    };
    let lantern = vec![("FCP", fcp), ("LCP", lcp)];
    let items: Vec<Value> = blocking
        .iter()
        .map(|(i, ms)| {
            let r = &requests[*i];
            json!({
                "url": r.url,
                "totalBytes": r.transfer_size,
                "wastedMs": if *ms >= RENDER_BLOCKING_MIN_MS { json!(ms) } else { Value::Null },
            })
        })
        .collect();
    let state = if blocking.is_empty() {
        State::Pass
    } else {
        State::Fail
    };
    Verdict::Judged(Insight {
        state,
        savings: Some(lantern),
        wasted_bytes: None,
        numeric: None,
        details: table(
            &[
                ("url", "url", "URL"),
                ("totalBytes", "bytes", "Transfer size"),
                ("wastedMs", "timespanMs", "Duration"),
            ],
            items,
        ),
        warnings: vec![
            "Only the blocking requests are deferred in the simulation; the requests that depend on them are not."
                .to_string(),
        ],
        modelled: true,
    })
}

// --- HTTP version ----------------------------------------------------------------------------------

const MODERN_HTTP: Spec = Spec {
    id: "modern-http-insight",
    title: "Old HTTP version for many requests",
    description: "Many requests to one origin use HTTP/1.x, which loads one file per connection. A newer version shares one connection.",
    category: Category::Lcp,
    key: Some("LCP"),
};

pub(super) fn modern_http_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&MODERN_HTTP, cx, judge_modern_http)
}

/// An origin with at least this many static requests is worth multiplexing.
const MULTIPLEX_MIN_REQUESTS: usize = 6;

fn judge_modern_http(cx: &AuditCx<'_>) -> Verdict {
    let requests = &cx.artifacts.network_requests;
    if let Some(v) = list_gap(cx, requests, "network") {
        return v;
    }
    // A request with no protocol recorded is left out of the judgement and named in a warning.
    // The audit errors only when no web request has a protocol at all.
    let web: Vec<&NetworkRequest> = requests.iter().filter(|r| is_web_url(&r.url)).collect();
    if !web.is_empty() && web.iter().all(|r| r.protocol.is_none()) {
        return Verdict::Error(
            "no web request has a protocol recorded, so the HTTP version cannot be judged"
                .to_string(),
        );
    }
    let unknown: Vec<&str> = web
        .iter()
        .filter(|r| r.protocol.is_none())
        .map(|r| r.url.as_str())
        .collect();
    let mut per_origin: Vec<(&str, usize)> = Vec::new();
    for request in requests
        .iter()
        .filter(|r| multiplexable(r) && !is_localhost(&r.url))
    {
        if let Some(origin) = origin_of(&request.url) {
            match per_origin.iter_mut().find(|(o, _)| *o == origin) {
                Some((_, n)) => *n += 1,
                None => per_origin.push((origin, 1)),
            }
        }
    }
    let mut http1: Vec<usize> = Vec::new();
    let mut seen_urls: Vec<&str> = Vec::new();
    for (index, request) in requests.iter().enumerate() {
        if seen_urls.contains(&request.url.as_str()) {
            continue;
        }
        let Some(protocol) = request.protocol.as_deref() else {
            continue;
        };
        if !is_http1(protocol) {
            continue;
        }
        let count = origin_of(&request.url)
            .and_then(|o| per_origin.iter().find(|(x, _)| *x == o))
            .map_or(0, |(_, n)| *n);
        if count < MULTIPLEX_MIN_REQUESTS {
            continue;
        }
        seen_urls.push(&request.url);
        http1.push(index);
    }
    let state = if http1.is_empty() {
        State::Pass
    } else {
        State::Fail
    };
    let items: Vec<Value> = http1
        .iter()
        .map(|i| {
            json!({
                "url": requests[*i].url,
                "protocol": requests[*i].protocol.clone().unwrap_or_default(),
            })
        })
        .collect();
    Verdict::Judged(Insight {
        state,
        // The simulator has no protocol change, so the savings are not computed: the audit is
        // numeric, and a failing page scores 0.
        savings: None,
        wasted_bytes: None,
        numeric: None,
        details: table(
            &[("url", "url", "URL"), ("protocol", "text", "Protocol")],
            items,
        ),
        warnings: {
            let mut warnings = Vec::new();
            if !http1.is_empty() {
                warnings.push("Savings from a protocol change are not simulated.".to_string());
            }
            if !unknown.is_empty() {
                warnings.push(format!(
                    "{} request(s) had no protocol recorded and were not judged: {}",
                    unknown.len(),
                    unknown.join(", ")
                ));
            }
            warnings
        },
        modelled: false,
    })
}

/// A static resource that the page could load over a shared connection (`isMultiplexableStaticAsset`):
/// small third-party resources from recognised entities are left out.
fn multiplexable(request: &NetworkRequest) -> bool {
    if !matches!(
        request.resource_type,
        ResourceType::Font
            | ResourceType::Image
            | ResourceType::Media
            | ResourceType::Script
            | ResourceType::Stylesheet
    ) {
        return false;
    }
    !(request.resource_size < 100 && request.entity.is_some() && !request.first_party)
}

fn is_http1(protocol: &str) -> bool {
    let lower = protocol.to_ascii_lowercase();
    lower.contains("http/0") || lower.contains("http/1")
}

fn is_web_url(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

fn is_localhost(url: &str) -> bool {
    url.contains("//localhost") || url.contains("//127.0.0.1")
}

/// `scheme://host[:port]` of an absolute URL.
fn origin_of(url: &str) -> Option<&str> {
    let scheme_end = url.find("://")? + 3;
    let rest = &url[scheme_end..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    Some(&url[..scheme_end + host_end])
}

// --- Network dependency tree -----------------------------------------------------------------------

const NETWORK_TREE: Spec = Spec {
    id: "network-dependency-tree-insight",
    title: "Chains of critical requests",
    description: "Requests that wait for an earlier request before they can start, which delays the first render.",
    category: Category::Lcp,
    key: None,
};

pub(super) fn network_dependency_tree_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&NETWORK_TREE, cx, judge_network_tree)
}

fn judge_network_tree(cx: &AuditCx<'_>) -> Verdict {
    let requests = &cx.artifacts.network_requests;
    if let Some(v) = list_gap(cx, requests, "network") {
        return v;
    }
    let Some(doc) = main_document(cx) else {
        return Verdict::Error("the main document request was not gathered".to_string());
    };
    let critical: Vec<bool> = requests
        .iter()
        .enumerate()
        .map(|(i, r)| i == doc || is_critical(r))
        .collect();
    // Each critical request's chain of initiators up to the document, when every link is critical.
    let mut chains: Vec<Vec<usize>> = Vec::new();
    for index in 0..requests.len() {
        if index == doc || !critical[index] {
            continue;
        }
        let Some(path) = chain_to_document(requests, index, doc) else {
            continue;
        };
        if path.iter().all(|i| critical[*i]) {
            chains.push(path);
        }
    }
    let fail = chains.iter().any(|path| path.len() >= 2);
    let doc_start = requests[doc].start_ms;
    // Each chain runs from the document (first) to its last request, which ends latest.
    let longest = chains
        .iter()
        .filter_map(|path| path.last())
        .map(|last| requests[*last].end_ms - doc_start)
        .fold(0.0_f64, f64::max);
    let tree = chains_to_tree(requests, doc, &chains);
    let details = json!({
        "type": "network-tree",
        "chains": tree,
        "longestChain": {"duration": (longest + 0.5).floor()},
    });
    Verdict::Judged(Insight {
        state: if fail { State::Fail } else { State::Pass },
        savings: None,
        wasted_bytes: None,
        numeric: None,
        details,
        warnings: vec![
            "Preconnect candidates need DNS and connection timings, which are not gathered; they are not listed."
                .to_string(),
        ],
        modelled: false,
    })
}

/// Whether a request is on the critical path (`isCritical`): the main document, or a non-image
/// request that is render-blocking or of at least medium priority and has an initiator.
fn is_critical(request: &NetworkRequest) -> bool {
    if request.resource_type == ResourceType::Document {
        return false;
    }
    if matches!(
        request.resource_type,
        ResourceType::Image | ResourceType::Xhr | ResourceType::Fetch
    ) || request
        .mime_type
        .as_deref()
        .is_some_and(|m| m.starts_with("image/"))
    {
        return false;
    }
    if request.initiator.is_none() {
        return false;
    }
    let high = request.priority >= Priority::Medium;
    high || request.render_blocking
}

/// Indices from the document down to `index`, following initiators; `None` when the chain does not
/// reach the document or loops.
fn chain_to_document(requests: &[NetworkRequest], index: usize, doc: usize) -> Option<Vec<usize>> {
    let mut path = vec![index];
    let mut current = index;
    for _ in 0..requests.len() {
        if current == doc {
            // Stored from the request up to the document, reversed so the document comes first.
            path.reverse();
            return Some(path);
        }
        let parent = requests[current].initiator?;
        if path.contains(&parent) {
            return None;
        }
        path.push(parent);
        current = parent;
    }
    None
}

/// The chains as Lighthouse's network tree: one node per request, children are the requests that
/// each one initiated, the longest-finishing branch first.
fn chains_to_tree(requests: &[NetworkRequest], doc: usize, chains: &[Vec<usize>]) -> Vec<Value> {
    let mut children: Vec<(usize, Vec<usize>)> = vec![(doc, Vec::new())];
    for path in chains {
        for pair in path.windows(2) {
            let (parent, child) = (pair[0], pair[1]);
            match children.iter_mut().find(|(p, _)| *p == parent) {
                Some((_, kids)) => {
                    if !kids.contains(&child) {
                        kids.push(child);
                    }
                }
                None => children.push((parent, vec![child])),
            }
        }
    }
    vec![tree_node(
        requests,
        &children,
        doc,
        requests[doc].start_ms,
        0,
    )]
}

/// Bounds the recursion of [`tree_node`]; a chain longer than this is cut.
const TREE_MAX_DEPTH: usize = 32;

fn tree_node(
    requests: &[NetworkRequest],
    children: &[(usize, Vec<usize>)],
    index: usize,
    doc_start: f64,
    depth: usize,
) -> Value {
    let request = &requests[index];
    let kids: Vec<Value> = if depth >= TREE_MAX_DEPTH {
        Vec::new()
    } else {
        children
            .iter()
            .find(|(p, _)| *p == index)
            .map(|(_, kids)| {
                kids.iter()
                    .map(|k| tree_node(requests, children, *k, doc_start, depth + 1))
                    .collect()
            })
            .unwrap_or_default()
    };
    json!({
        "request": request.url,
        "transferSize": request.transfer_size,
        "startTime": request.start_ms - doc_start,
        "endTime": request.end_ms - doc_start,
        "children": kids,
    })
}
