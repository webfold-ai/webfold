//! Site-level network facts: TLS certificate and protocol, negotiated HTTP version, compression, user-agent variants, well-known paths, and read-only API exposure probes.
//!
//! Contract: this file owns `NetFacts` and `collect`. Add fields to `NetFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.
//!
//! Requests go through `cx.backend`, with two exceptions that open their own sockets and only run
//! when `cx.options.live_network` is set: the TLS handshake (`crate::ssl_chain`) and the time to the
//! response head (a `transport` request, see `net/live.rs`). Every collection makes at most
//! `request::REQUEST_BUDGET` requests, each with a 15 s deadline (10 s for the archive lookup).

mod html;
#[cfg(feature = "native")]
mod live;
mod probes;
mod request;
mod tls;

use super::ProbeCx;
use crate::seo_audit::CrawledPage;
use request::{header, Budget, TIMEOUT_MS};
use std::time::Instant;

/// TLS certificate and protocol facts for the origin, from one handshake on port 443.
#[derive(Debug, Clone)]
pub struct TlsFacts {
    /// True when the system trust store and the hostname verify the chain (rustls decides).
    pub verified: bool,
    /// The verification error, when `verified` is false. None otherwise.
    pub verify_error: Option<String>,
    /// Certificate subject commonName. None when the certificate has none.
    pub subject_cn: Option<String>,
    /// Certificate issuer commonName. None when the certificate has none.
    pub issuer_cn: Option<String>,
    /// `notBefore` as `YYYY-MM-DDTHH:MM:SSZ`.
    pub not_before: Option<String>,
    /// `notAfter` as `YYYY-MM-DDTHH:MM:SSZ`.
    pub not_after: Option<String>,
    /// Whole days from now until `notAfter`, floored: negative once expired. None when the
    /// expiry did not parse.
    pub days_until_expiry: Option<i64>,
    /// dNSName entries of the subjectAltName extension. Empty when the certificate has none.
    pub san_dns_names: Vec<String>,
    /// Certificates the server presented, leaf included.
    pub chain_len: usize,
    /// Negotiated TLS version, for example "TLSv1.3". None when the handshake did not complete.
    pub protocol: Option<String>,
    /// ALPN protocol the server selected from `h2` and `http/1.1`. None when it selected none.
    pub alpn: Option<String>,
    /// True when a SAN dNSName (or, with no SAN, the commonName) matches the origin's host,
    /// with `*.` covering exactly one label.
    pub hostname_matches: bool,
}

/// How one target's response was encoded, from a request that asked for `gzip, br, zstd` and a
/// plain request for the same URL.
#[derive(Debug, Clone, Default)]
pub struct CompressionFact {
    /// The URL requested. The start page first, then the stylesheets and scripts it names.
    pub url: String,
    /// `"document"` for the start page, `"stylesheet"` or `"script"` for a subresource.
    pub kind: String,
    /// The `Content-Encoding` the encoded request got back. None when the body was not encoded
    /// or the request failed.
    pub content_encoding: Option<String>,
    /// Bytes on the wire for the encoded request. None when the request failed or the body was
    /// over the 2 MiB cap.
    pub encoded_bytes: Option<u64>,
    /// Bytes of the plain (identity) body. None when the request failed or the body was over
    /// the 2 MiB cap.
    pub identity_bytes: Option<u64>,
    /// Why one of the two requests failed, when one did.
    pub error: Option<String>,
}

/// The start page as one user agent received it. Empty fields mean the request failed; `error`
/// says why.
#[derive(Debug, Clone, Default)]
pub struct UaVariantFact {
    /// The label of the user agent: `Googlebot`, `Bingbot`, `GPTBot`, `ClaudeBot`, `Claude-User`,
    /// `ChatGPT-User`, `PerplexityBot`, `Mobile Safari` or `Desktop Chrome`.
    pub agent: String,
    /// Final HTTP status after redirects; 0 when the request failed.
    pub status: u16,
    /// Body length in bytes.
    pub bytes: usize,
    /// `<title>` text, from `crate::seo::analyze`.
    pub title: String,
    /// SHA-256 hex of the rendered visible text. Equal hashes mean the same visible text.
    pub text_hash: String,
    /// Canonical href. None when the page has none.
    pub canonical: Option<String>,
    /// Robots meta content. None when the page has none.
    pub robots_meta: Option<String>,
    /// Word count of the rendered content.
    pub word_count: usize,
    /// The response headers this collector keeps: `content-type`, `x-robots-tag`, `vary`,
    /// `crawler-price`, `crawler-max-price`, `crawler-exposed`, `www-authenticate`,
    /// `cf-mitigated` and `retry-after`. Names are lowercased; order is response order.
    pub headers: Vec<(String, String)>,
    /// Internal plus external links in the rendered page.
    pub link_count: usize,
    /// Why the request failed, when it did.
    pub error: Option<String>,
}

/// One well-known, discovery or markdown-twin URL, probed with a GET that follows redirects.
#[derive(Debug, Clone, Default)]
pub struct WellKnownFact {
    /// The URL requested.
    pub url: String,
    /// Final status after redirects; 0 when the request failed.
    pub status: u16,
    /// `Content-Type` of the final response.
    pub content_type: Option<String>,
    /// Body length in bytes.
    pub bytes: usize,
    /// The first 16 KiB of the body, as text.
    pub body_prefix: String,
    /// True when the whole body parses as JSON. False for bodies over 1 MiB, which are not parsed.
    pub parses_as_json: bool,
    /// Why the request failed, when it did.
    pub error: Option<String>,
}

/// The web app manifest: the `<link rel="manifest">` target when the start page names one,
/// otherwise the first of `/manifest.json` or `/site.webmanifest` that answers 200 with JSON.
/// None when neither exists.
#[derive(Debug, Clone, Default)]
pub struct ManifestFact {
    /// The manifest URL.
    pub url: String,
    /// Final status of that request.
    pub status: u16,
    /// The manifest `name`, when it is a string.
    pub name: Option<String>,
    /// The manifest `short_name`, when it is a string.
    pub short_name: Option<String>,
    /// Entries in the manifest `icons` array. Zero when absent or not an array.
    pub icons: usize,
    /// The manifest `start_url`, when it is a string.
    pub start_url: Option<String>,
    /// The manifest `display`, when it is a string.
    pub display: Option<String>,
}

/// One URL-shape probe of the start page. Redirects are not followed except for the AMP twin.
#[derive(Debug, Clone, Default)]
pub struct UrlShapeFact {
    /// `"uppercase_path"`, `"utm_query"` or `"amp_twin"`.
    pub probe: String,
    /// The URL requested.
    pub url: String,
    /// Status of the first response (0 when the request failed).
    pub status: u16,
    /// The response `Location` header, when there is one.
    pub location: Option<String>,
    /// Canonical href of the AMP twin. None for the other probes, and for a page with none.
    pub canonical: Option<String>,
    /// For the AMP twin: true when `<html>` has the `amp` attribute or the lightning-bolt marker.
    /// None for the other probes.
    pub amp_marker: Option<bool>,
    /// Why the request failed, when it did.
    pub error: Option<String>,
}

/// One read-only API exposure probe: a GET, redirects not followed, no credentials.
#[derive(Debug, Clone, Default)]
pub struct ApiProbeFact {
    /// The URL requested.
    pub url: String,
    /// Status of the response; 0 when the request failed.
    pub status: u16,
    /// `Content-Type` of the response.
    pub content_type: Option<String>,
    /// The first 2 KiB of the body, as text.
    pub body_prefix: String,
    /// True when the whole body parses as JSON. False for bodies over 1 MiB, which are not parsed.
    pub looks_like_json: bool,
    /// Why the request failed, when it did.
    pub error: Option<String>,
}

/// See the module doc. Every field is empty or `None` when the fact was not collected.
#[derive(Debug, Clone, Default)]
pub struct NetFacts {
    /// Why collection failed or was skipped, when it was: a TLS or timing failure, a skipped
    /// live probe, or the request budget running out. Several notes are joined with `; `.
    pub error: Option<String>,
    /// TLS facts for an https origin on port 443, only when `live_network` is set and the
    /// handshake completed. None for http origins, offline runs and failed handshakes.
    pub tls: Option<TlsFacts>,
    /// True when the TLS handshake selected `h2` by ALPN, false when it selected another
    /// protocol or none, and None when no handshake was made.
    pub http2: Option<bool>,
    /// True when the start page's `Alt-Svc` header lists an `h3` protocol. False when the header
    /// is absent or the start page was not fetched.
    pub http3_advertised: bool,
    /// Milliseconds from sending the start-page request to receiving the response head. It
    /// includes TCP connect and the TLS handshake of a new socket, because the transport does
    /// not expose them separately. None when `live_network` is unset or the request failed.
    pub ttfb_ms: Option<u64>,
    /// Encoding facts for the start page and up to ten stylesheets and scripts it names.
    pub compression: Vec<CompressionFact>,
    /// The start page as each of the nine user agents received it. Empty when offline.
    pub ua_variants: Vec<UaVariantFact>,
    /// Every well-known, discovery and markdown-twin URL probed, in probe order.
    pub well_known: Vec<WellKnownFact>,
    /// The web app manifest. None when neither a link nor a default manifest answered with JSON.
    pub manifest: Option<ManifestFact>,
    /// The RSL licence document named by a `License:` line in robots.txt. None when robots.txt
    /// names none or the request failed (the failure is in its `error`).
    pub rsl_licence: Option<WellKnownFact>,
    /// The URL-shape probes. Empty when the start URL is not a valid URL.
    pub url_shapes: Vec<UrlShapeFact>,
    /// The read-only API exposure probes. Empty unless `api_probes` is set.
    pub api_probes: Vec<ApiProbeFact>,
    /// True when the Wayback Machine has a snapshot closest to the start URL, false when it has
    /// none, None when the lookup failed or `live_network` is unset.
    pub wayback_available: Option<bool>,
    /// Timestamp (`YYYYMMDDhhmmss`) of the closest snapshot. None when there is none.
    pub wayback_closest: Option<String>,
    /// Requests this collector made, across every probe, including the TLS handshake.
    pub requests_made: usize,
    /// Wall-clock time of this collector in milliseconds.
    pub elapsed_ms: u64,
}

/// Site-level network facts: TLS certificate and protocol, negotiated HTTP version, compression, user-agent variants, well-known paths, and read-only API exposure probes.
pub fn collect(cx: &ProbeCx<'_>, pages: &[CrawledPage]) -> NetFacts {
    let started = Instant::now();
    let mut facts = NetFacts::default();
    let mut budget = Budget::default();
    let mut notes: Vec<String> = Vec::new();

    let crawled = pages.iter().find(|p| p.url == cx.start).or(pages.first());
    let mut start_html = crawled.map(|p| p.html.clone()).unwrap_or_default();
    let crawled_headers = crawled.map(|p| p.headers.clone()).unwrap_or_default();

    if cx.options.live_network {
        live_collect(cx, &mut budget, &mut facts, &mut notes);
    }

    if start_html.is_empty() {
        let fetched = request::get(
            cx,
            &mut budget,
            cx.start,
            &request::options(true, TIMEOUT_MS),
        );
        match fetched {
            Ok(resp) => start_html = String::from_utf8_lossy(&resp.body).into_owned(),
            Err(e) => notes.push(format!("start page: {e}")),
        }
    }

    let mut targets = vec![(cx.start.to_string(), "document")];
    targets.extend(probes::text_subresources(cx.start, &start_html));
    let (compression, identity_headers) = probes::compression(cx, &mut budget, &targets);
    facts.compression = compression;

    let start_headers = if crawled_headers.is_empty() {
        identity_headers.unwrap_or_default()
    } else {
        crawled_headers
    };
    facts.http3_advertised =
        header(&start_headers, "alt-svc").is_some_and(|v| alt_svc_offers_h3(&v));

    facts.ua_variants = probes::ua_variants(cx, &mut budget);

    let sweep = probes::well_known(cx, &mut budget, &start_html);
    facts.well_known = sweep.facts;
    facts.manifest = sweep.manifest;
    facts.rsl_licence = sweep.rsl_licence;

    facts.url_shapes = probes::url_shapes(cx, &mut budget, &start_html);

    if cx.options.api_probes {
        facts.api_probes = probes::api_probes(cx, &mut budget);
    }

    if cx.options.live_network {
        let (available, closest) = probes::wayback(cx, &mut budget);
        facts.wayback_available = available;
        facts.wayback_closest = closest;
    }

    if budget.refused() > 0 {
        notes.push(format!(
            "request budget of {} reached: {} request(s) skipped",
            request::REQUEST_BUDGET,
            budget.refused()
        ));
    }
    facts.requests_made = budget.used();
    facts.elapsed_ms = started.elapsed().as_millis() as u64;
    if !notes.is_empty() {
        facts.error = Some(notes.join("; "));
    }
    facts
}

/// Whether an `Alt-Svc` value lists an HTTP/3 protocol: a token whose protocol id is `h3` or
/// begins `h3-` (for example `h3=":443"; ma=86400`).
fn alt_svc_offers_h3(value: &str) -> bool {
    value.split(',').any(|entry| {
        let protocol = entry.trim().split('=').next().unwrap_or("").trim();
        protocol == "h3" || protocol.starts_with("h3-")
    })
}

/// The live part of collection: the TLS handshake and the time to the start page's head. Both
/// open their own sockets, so each is charged to the budget and runs only with `live_network`.
#[cfg(feature = "native")]
fn live_collect(
    cx: &ProbeCx<'_>,
    budget: &mut Budget,
    facts: &mut NetFacts,
    notes: &mut Vec<String>,
) {
    match url::Url::parse(cx.origin) {
        Ok(origin) if origin.scheme() == "https" => match origin.host_str() {
            Some(host) if origin.port().is_none() => {
                if budget.take() {
                    match live::tls_report(cx.rt, host) {
                        Ok(report) => {
                            let tls = tls::facts_from_report(host, report, tls::now_unix());
                            facts.http2 = Some(tls.alpn.as_deref() == Some("h2"));
                            facts.tls = Some(tls);
                        }
                        Err(e) => notes.push(e),
                    }
                } else {
                    notes.push("TLS facts skipped: request budget spent".to_string());
                }
            }
            _ => {
                notes.push("TLS facts skipped: origin is not on the default https port".to_string())
            }
        },
        Ok(_) => {}
        Err(e) => notes.push(format!("origin does not parse: {e}")),
    }

    if budget.take() {
        match live::time_to_head(cx.rt, cx.start, TIMEOUT_MS) {
            Ok(ms) => facts.ttfb_ms = Some(ms),
            Err(e) => notes.push(e),
        }
    }
}

/// Without the native feature there is no TLS stack or transport client to measure with.
#[cfg(not(feature = "native"))]
fn live_collect(
    _cx: &ProbeCx<'_>,
    _budget: &mut Budget,
    _facts: &mut NetFacts,
    notes: &mut Vec<String>,
) {
    notes.push("TLS and timing facts need the native feature".to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::{FetchBackend, FetchOptions, FetchResponse};
    use crate::seo_probe::AuditOptions;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// One canned response. `ua_contains` makes it match only when the request's user agent
    /// contains that text. `needs_encoding` makes it match only when the request carries an
    /// `Accept-Encoding` extra header.
    #[derive(Clone)]
    struct Route {
        url: String,
        ua_contains: Option<&'static str>,
        needs_encoding: bool,
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    fn route(url: &str, status: u16, body: &str) -> Route {
        Route {
            url: url.to_string(),
            ua_contains: None,
            needs_encoding: false,
            status,
            headers: Vec::new(),
            body: body.as_bytes().to_vec(),
        }
    }

    /// In-memory backend. Matches the most specific route; anything else is a 404.
    struct MockSite {
        routes: Vec<Route>,
        requests: AtomicUsize,
    }

    impl MockSite {
        fn new(routes: Vec<Route>) -> Self {
            Self {
                routes,
                requests: AtomicUsize::new(0),
            }
        }
    }

    impl FetchBackend for MockSite {
        fn fetch<'a>(
            &'a self,
            url: &'a str,
            options: &'a FetchOptions,
        ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
            Box::pin(async move {
                self.requests.fetch_add(1, Ordering::SeqCst);
                let ua = options.user_agent.clone().unwrap_or_default();
                let encoded = options.extra_headers.as_ref().is_some_and(|h| {
                    h.iter()
                        .any(|(k, v)| k == "Accept-Encoding" && v.contains("gzip"))
                });
                let hit = self.routes.iter().find(|r| {
                    r.url == url && r.ua_contains.is_none_or(|needle| ua.contains(needle))
                });
                match hit {
                    Some(r) => {
                        let mut headers = r.headers.clone();
                        let mut body = r.body.clone();
                        if encoded && r.needs_encoding {
                            headers.push(("Content-Encoding".to_string(), "gzip".to_string()));
                            body.truncate(body.len() / 10 + 1);
                        }
                        Ok(FetchResponse {
                            status: r.status,
                            headers,
                            body,
                        })
                    }
                    None => Ok(FetchResponse {
                        status: 404,
                        headers: Vec::new(),
                        body: Vec::new(),
                    }),
                }
            })
        }
    }

    const START: &str = "https://site.test/about";
    const ORIGIN: &str = "https://site.test";

    fn run(site: &MockSite, options: &AuditOptions, start: &str) -> NetFacts {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let cx = ProbeCx {
            rt: rt.handle(),
            backend: site,
            start,
            origin: ORIGIN,
            options,
        };
        // The crawl gives the start page its HTML and headers; here the body is fetched once.
        let html = rt
            .block_on(site.fetch(start, &FetchOptions::default()))
            .map(|r| String::from_utf8_lossy(&r.body).into_owned())
            .unwrap_or_default();
        site.requests.store(0, Ordering::SeqCst);
        let page = crate::seo_audit::CrawledPage {
            url: start.to_string(),
            status: 200,
            analysis: Default::default(),
            html,
            headers: Vec::new(),
            fetch_ms: 0,
        };
        collect(&cx, &[page])
    }

    #[test]
    fn ua_variants_record_the_bot_body_and_the_blocking_status() {
        let mut bot = route(
            START,
            200,
            "<html><head><title>Bot Title</title></head><body><p>bot text</p></body></html>",
        );
        bot.ua_contains = Some("Googlebot");
        bot.headers = vec![("X-Robots-Tag".to_string(), "noindex".to_string())];
        let mut gpt = route(START, 403, "blocked");
        gpt.ua_contains = Some("GPTBot");
        gpt.headers = vec![
            ("cf-mitigated".to_string(), "challenge".to_string()),
            ("Server".to_string(), "x".to_string()),
        ];
        let human = route(
            START,
            200,
            "<html><head><title>Human Title</title></head><body><p>human text</p></body></html>",
        );
        let site = MockSite::new(vec![bot, gpt, human]);

        let facts = run(&site, &AuditOptions::offline(), START);
        assert_eq!(facts.ua_variants.len(), 9);
        let by = |agent: &str| {
            facts
                .ua_variants
                .iter()
                .find(|v| v.agent == agent)
                .expect("variant")
        };
        assert_eq!(by("Googlebot").title, "Bot Title");
        assert_eq!(by("Googlebot").status, 200);
        assert_eq!(
            by("Googlebot").headers,
            vec![("x-robots-tag".to_string(), "noindex".to_string())]
        );
        assert_eq!(by("GPTBot").status, 403);
        assert_eq!(
            by("GPTBot").headers,
            vec![("cf-mitigated".to_string(), "challenge".to_string())]
        );
        assert_eq!(by("Desktop Chrome").title, "Human Title");
        assert_ne!(by("Googlebot").text_hash, by("Desktop Chrome").text_hash);
        assert_eq!(by("Desktop Chrome").text_hash.len(), 64);
    }

    #[test]
    fn well_known_probe_parses_a_json_manifest_linked_from_the_start_page() {
        let html = r#"<html><head><link rel="manifest" href="/site.webmanifest"></head><body>x</body></html>"#;
        let manifest = r#"{"name":"Site Name","short_name":"Site","icons":[{"src":"a.png"},{"src":"b.png"}],"start_url":"/","display":"standalone"}"#;
        let site = MockSite::new(vec![
            route(START, 200, html),
            route("https://site.test/site.webmanifest", 200, manifest),
        ]);
        let facts = run(&site, &AuditOptions::offline(), START);
        let m = facts.manifest.expect("manifest fact");
        assert_eq!(m.url, "https://site.test/site.webmanifest");
        assert_eq!(m.status, 200);
        assert_eq!(m.name.as_deref(), Some("Site Name"));
        assert_eq!(m.short_name.as_deref(), Some("Site"));
        assert_eq!(m.icons, 2);
        assert_eq!(m.start_url.as_deref(), Some("/"));
        assert_eq!(m.display.as_deref(), Some("standalone"));
        let entry = facts
            .well_known
            .iter()
            .find(|w| w.url == "https://site.test/site.webmanifest")
            .expect("probed");
        assert!(entry.parses_as_json);
    }

    #[test]
    fn uppercase_probe_records_the_301_and_its_location() {
        let mut moved = route("https://site.test/ABOUT", 301, "");
        moved.headers = vec![(
            "Location".to_string(),
            "https://site.test/about".to_string(),
        )];
        let site = MockSite::new(vec![moved]);
        let facts = run(&site, &AuditOptions::offline(), START);
        let shape = facts
            .url_shapes
            .iter()
            .find(|s| s.probe == "uppercase_path")
            .expect("uppercase probe");
        assert_eq!(shape.url, "https://site.test/ABOUT");
        assert_eq!(shape.status, 301);
        assert_eq!(shape.location.as_deref(), Some("https://site.test/about"));
        assert!(facts
            .url_shapes
            .iter()
            .any(|s| s.probe == "utm_query" && s.url.ends_with("?utm_source=x")));
    }

    #[test]
    fn amp_twin_is_fetched_and_its_marker_read() {
        let html = r#"<html><head><link rel="amphtml" href="/about/amp"></head></html>"#;
        let amp = r#"<html amp><head><link rel="canonical" href="https://site.test/about"><title>AMP</title></head><body>amp</body></html>"#;
        let site = MockSite::new(vec![
            route(START, 200, html),
            route("https://site.test/about/amp", 200, amp),
        ]);
        let facts = run(&site, &AuditOptions::offline(), START);
        let twin = facts
            .url_shapes
            .iter()
            .find(|s| s.probe == "amp_twin")
            .expect("amp twin");
        assert_eq!(twin.status, 200);
        assert_eq!(twin.amp_marker, Some(true));
        assert_eq!(twin.canonical.as_deref(), Some("https://site.test/about"));
    }

    #[test]
    fn api_probes_are_skipped_unless_enabled() {
        let site = MockSite::new(Vec::new());
        let mut options = AuditOptions::offline();
        options.api_probes = false;
        let facts = run(&site, &options, START);
        assert!(facts.api_probes.is_empty());

        options.api_probes = true;
        let facts = run(&site, &options, START);
        assert_eq!(facts.api_probes.len(), 15);
        assert!(facts.api_probes.iter().all(|p| p.url.starts_with(ORIGIN)));
        assert!(facts.api_probes.iter().any(|p| p.url.contains("__schema")));
    }

    #[test]
    fn offline_run_produces_no_tls_or_timing_or_archive_fact() {
        let site = MockSite::new(Vec::new());
        let facts = run(&site, &AuditOptions::offline(), START);
        assert!(facts.tls.is_none());
        assert!(facts.http2.is_none());
        assert!(facts.ttfb_ms.is_none());
        assert!(facts.wayback_available.is_none());
        assert!(facts.error.is_none(), "unexpected note: {:?}", facts.error);
    }

    #[test]
    fn compression_uses_the_encoded_request_and_reports_both_sizes() {
        let html = r#"<html><head><link rel="stylesheet" href="/s.css"></head><body><script src="/a.js"></script></body></html>"#;
        let body = "x".repeat(500);
        let mut doc = route(START, 200, html);
        doc.needs_encoding = false;
        let mut css = route("https://site.test/s.css", 200, &body);
        css.needs_encoding = true;
        let site = MockSite::new(vec![
            doc,
            css,
            route("https://site.test/a.js", 200, "js();"),
        ]);
        let facts = run(&site, &AuditOptions::offline(), START);
        assert_eq!(facts.compression.len(), 3);
        assert_eq!(facts.compression[0].kind, "document");
        let css_fact = facts
            .compression
            .iter()
            .find(|c| c.kind == "stylesheet")
            .expect("css");
        assert_eq!(css_fact.content_encoding.as_deref(), Some("gzip"));
        assert_eq!(css_fact.identity_bytes, Some(500));
        assert!(css_fact.encoded_bytes.is_some_and(|b| b < 500));
        let js = facts
            .compression
            .iter()
            .find(|c| c.kind == "script")
            .expect("js");
        assert_eq!(js.content_encoding, None);
    }

    #[test]
    fn request_count_stays_within_the_budget_on_a_large_page() {
        let mut html = String::from("<html><head>");
        for i in 0..200 {
            html.push_str(&format!(r#"<script src="/s{i}.js"></script>"#));
        }
        html.push_str("</head></html>");
        let site = MockSite::new(vec![route(START, 200, &html)]);
        let facts = run(&site, &AuditOptions::offline(), START);
        assert!(facts.requests_made <= request::REQUEST_BUDGET);
        assert_eq!(facts.requests_made, site.requests.load(Ordering::SeqCst));
        assert_eq!(facts.compression.len(), 11);
    }

    #[test]
    fn alt_svc_h3_is_recognised_by_protocol_token_only() {
        assert!(alt_svc_offers_h3(r#"h3=":443"; ma=86400"#));
        assert!(alt_svc_offers_h3(r#"h2=":443", h3-29=":443""#));
        assert!(!alt_svc_offers_h3(r#"h2=":443""#));
        assert!(!alt_svc_offers_h3("clear"));
    }
}

#[cfg(test)]
mod tmp_live_probe {
    use super::*;
    #[test]
    fn tmp_live_probe() {
        let backend = crate::fetch::native::NativeFetcher::new();
        let rt = tokio::runtime::Runtime::new().expect("rt");
        let options = crate::seo_probe::AuditOptions::default();
        let cx = ProbeCx { rt: rt.handle(), backend: &backend, start: "https://example.com/", origin: "https://example.com", options: &options };
        let facts = collect(&cx, &[]);
        eprintln!("TLS={:?}", facts.tls);
        eprintln!("HTTP2={:?} H3={} TTFB={:?} ERR={:?} REQS={} MS={}", facts.http2, facts.http3_advertised, facts.ttfb_ms, facts.error, facts.requests_made, facts.elapsed_ms);
        for c in &facts.compression { eprintln!("COMP {:?}", c); }
        for u in &facts.ua_variants { eprintln!("UA {} {} {} {:?}", u.agent, u.status, u.bytes, u.error); }
        eprintln!("WK {:?}", facts.well_known.iter().filter(|w| w.status == 200).map(|w| w.url.clone()).collect::<Vec<_>>());
        eprintln!("SHAPES {:?}", facts.url_shapes);
        eprintln!("WAYBACK {:?} {:?}", facts.wayback_available, facts.wayback_closest);
    }
}
