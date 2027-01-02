//! Site-level network facts: TLS certificate and protocol, negotiated HTTP version, compression, user-agent variants, well-known paths, and read-only API exposure probes.
//!
//! Contract: this file owns `NetFacts` and `collect`. Add fields to `NetFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.
//!
//! Requests go through `cx.backend`, with two exceptions that open their own sockets and only run
//! when `cx.options.live_network` is set: the TLS handshake (`crate::ssl_chain`) and the time to the
//! response head (a `transport` request, see `net/live.rs`). Every collection makes at most
//! `request::REQUEST_BUDGET` requests, each with a 15 s deadline (10 s for the archive lookup).

mod backend;
pub(crate) mod contracts;
mod dns;
mod html;
#[cfg(feature = "native")]
mod live;
mod probes;
mod request;
mod tls;

pub use dns::{AgentDnsFacts, SvcbRecord};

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
    /// The `@type` values of the body's JSON-LD blocks, deduplicated in first-seen order. Empty
    /// when the body has no JSON-LD or the request failed.
    pub jsonld_types: Vec<String>,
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
    /// `Content-Type` of the manifest response.
    pub content_type: Option<String>,
    /// The `sizes` string of each icon that has one, in icon order.
    pub icon_sizes: Vec<String>,
    /// The `purpose` string of each icon that has one, in icon order.
    pub icon_purposes: Vec<String>,
    /// The manifest `theme_color`, when it is a string.
    pub theme_color: Option<String>,
    /// The manifest `background_color`, when it is a string.
    pub background_color: Option<String>,
    /// Why the body is not usable, when the response answered 2xx but the body is not JSON (or is
    /// over 1 MiB). None when it parses, and None for a non-2xx answer.
    pub parse_error: Option<String>,
}

/// A Supabase project found in a crawled page: its URL, and the read-only table probes made with
/// the page's anon key. The key and any row content are never stored.
#[derive(Debug, Clone, Default)]
pub struct SupabaseFact {
    /// `https://<ref>.supabase.co`, as found in the page.
    pub project_url: String,
    /// True when an anon key (a JWT whose payload has `"role":"anon"`) was found. Always true
    /// when the fact exists.
    pub anon_key_found: bool,
    /// Up to five table names from `.from('name')` calls in the page: `(table, status, has_row)`.
    /// Status is 0 when the request failed or the URL was refused by the destination guard.
    /// `has_row` is true when the response is a JSON array with at least one item.
    pub tables_probed: Vec<(String, u16, bool)>,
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

/// The advertised Markdown twin of one page: the target of the page's own `rel=alternate`
/// `type=text/markdown` link (or Markdown `Link` header), fetched as the collector found it.
/// Empty list when no crawled page advertises a Markdown twin or none was fetched.
#[derive(Debug, Clone, Default)]
pub struct TwinFact {
    /// The page that advertises the twin.
    pub page_url: String,
    /// The twin URL the advertisement resolves to.
    pub target_url: String,
    /// Final status of the twin request; 0 when the request failed.
    pub status: u16,
    /// `Content-Type` of the twin response.
    pub content_type: Option<String>,
    /// Body length in bytes.
    pub bytes: usize,
    /// The first 16 KiB of the twin body, as text.
    pub body_prefix: String,
    /// Why the request failed, when it did.
    pub error: Option<String>,
}

/// The OAuth issuer one origin's protected-resource metadata names, and that issuer's own
/// authorization-server metadata, fetched wherever the issuer lives (across origins).
#[derive(Debug, Clone, Default)]
pub struct IssuerMetaFact {
    /// The issuer URL the protected-resource metadata names.
    pub issuer_url: String,
    /// The issuer's `/.well-known/oauth-authorization-server` response. Its fields mean what
    /// they mean for a `WellKnownFact`; `error` says why the fetch failed when it did.
    pub metadata: WellKnownFact,
    /// Whether the metadata's own `issuer` claim equals the named issuer URL. None when the
    /// metadata was not usable JSON with an issuer claim.
    pub issuer_matches: Option<bool>,
}

/// One read-only API exposure probe: a GET, redirects not followed, no credentials.
#[derive(Debug, Clone, Default)]
pub struct ApiProbeFact {
    /// Which probe made the request: `graphql-typename`, `graphql-introspection`,
    /// `graphql-get-mutation`, `path` (the fixed API paths) or `admin-path`.
    pub probe: &'static str,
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
    /// Milliseconds for a TCP connect and TLS handshake to the origin, measured around the TLS
    /// inspection of the origin (the inspection's chain read is included). Only for an https
    /// origin on the default port whose handshake completed. None otherwise.
    pub connect_ms: Option<u64>,
    /// `ttfb_ms` minus `connect_ms`: the server's own response time. The two are measured on
    /// different sockets, so this is an estimate. None unless both are known.
    pub server_response_ms: Option<u64>,
    /// Protocol of the start document: `h2` or `http/1.1`, from the ALPN the TLS handshake
    /// selected (no ALPN means `http/1.1`). None for http origins and failed handshakes.
    pub protocol: Option<String>,
    /// Supabase project found in a crawled page, with its read-only table probes. None when no
    /// page has a project URL and an anon key, or when live probes are off.
    pub supabase: Option<SupabaseFact>,
    /// Encoding facts for the start page and up to ten stylesheets and scripts it names.
    pub compression: Vec<CompressionFact>,
    /// The start page as each of the nine user agents received it. Empty when offline.
    pub ua_variants: Vec<UaVariantFact>,
    /// Every well-known, discovery and markdown-twin URL probed, in probe order.
    pub well_known: Vec<WellKnownFact>,
    /// Advisory codes from complete published contracts, empty without evidence.
    pub contract_issues: std::collections::BTreeSet<&'static str>,
    /// The web app manifest. None when neither a link nor a default manifest answered with JSON.
    pub manifest: Option<ManifestFact>,
    /// The RSL licence document named by a `License:` line in robots.txt. None when robots.txt
    /// names none or the request failed (the failure is in its `error`).
    pub rsl_licence: Option<WellKnownFact>,
    /// The URL-shape probes. Empty when the start URL is not a valid URL.
    pub url_shapes: Vec<UrlShapeFact>,
    /// The read-only API exposure probes. Empty unless `api_probes` is set.
    pub api_probes: Vec<ApiProbeFact>,
    /// The advertised Markdown twins of the crawled pages, fetched. Empty when no crawled page
    /// advertises a Markdown twin (the common case) or the page limit of the probe was reached.
    pub markdown_twins: Vec<TwinFact>,
    /// The OAuth issuer the protected-resource metadata names and its authorization-server
    /// metadata, when the origin publishes the metadata and names an HTTPS issuer. None otherwise.
    pub issuer_metadata: Option<IssuerMetaFact>,
    /// The `_agents` SVCB discovery records of the origin host, asked at two public DoH
    /// resolvers. None when the origin has no name the check applies to (an IP address or a
    /// reserved name), so the records were never asked for.
    pub agent_dns: Option<AgentDnsFacts>,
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
    facts.contract_issues = sweep.contract_issues;
    facts.well_known = sweep.facts;
    facts.manifest = sweep.manifest;
    facts.rsl_licence = sweep.rsl_licence;

    facts.url_shapes = probes::url_shapes(cx, &mut budget, &start_html);

    facts.markdown_twins = probes::advertised_twins(cx, &mut budget, pages);
    facts.issuer_metadata = probes::issuer_metadata(cx, &mut budget, &facts.well_known);
    facts.agent_dns = probes::agent_dns(cx, &mut budget);

    if cx.options.api_probes {
        facts.api_probes = probes::api_probes(cx, &mut budget);
        let known: std::collections::HashSet<String> =
            facts.api_probes.iter().map(|p| p.url.clone()).collect();
        facts
            .api_probes
            .extend(backend::admin_probes(cx, &mut budget, pages, &known));
        if cx.options.live_network {
            facts.supabase = backend::supabase_probe(cx, &mut budget, pages);
        }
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
                    let started = Instant::now();
                    match live::tls_report(cx.rt, host) {
                        Ok(report) => {
                            let connect = started.elapsed().as_millis() as u64;
                            let tls = tls::facts_from_report(host, report, tls::now_unix());
                            facts.http2 = Some(tls.alpn.as_deref() == Some("h2"));
                            facts.protocol = Some(protocol_from_alpn(tls.alpn.as_deref()));
                            facts.connect_ms = Some(connect);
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
            Ok(ms) => {
                facts.ttfb_ms = Some(ms);
                facts.server_response_ms = facts
                    .connect_ms
                    .and_then(|connect| server_response_ms(ms, connect));
            }
            Err(e) => notes.push(e),
        }
    }
}

/// The protocol the ALPN answer names: `h2` for `h2`, otherwise `http/1.1` (a TLS handshake with
/// no ALPN answer means HTTP/1.1).
#[cfg_attr(not(feature = "native"), allow(dead_code))]
fn protocol_from_alpn(alpn: Option<&str>) -> String {
    match alpn {
        Some("h2") => "h2".to_string(),
        _ => "http/1.1".to_string(),
    }
}

/// `ttfb_ms` minus `connect_ms`. None when the connect time exceeds the time to head, which means
/// the two samples disagree and no estimate is safe.
#[cfg_attr(not(feature = "native"), allow(dead_code))]
fn server_response_ms(ttfb_ms: u64, connect_ms: u64) -> Option<u64> {
    ttfb_ms.checked_sub(connect_ms)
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
            max_pages: 50,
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
            final_url: None,
            url: start.to_string(),
            status: 200,
            analysis: Default::default(),
            html,
            headers: Vec::new(),
            fetch_ms: 0,
            ..Default::default()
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
    fn agent_contract_checks_use_complete_bytes_and_separate_retired_designs() {
        let old = r#"{"openapi":"3.1.0","x-tascloud-deployment-status":"historical_design_not_verified","paths":{"/write":{"post":{}}}}"#;
        let doc = serde_json::json!({
            "openapi":"3.1.0","info":{"description":"x".repeat(20000)},
            "paths":{"/jobs":{"post":{"operationId":"createJob","summary":"Run a job",
                "responses":{"202":{"description":"Accepted"}}}}}
        });
        let url = "https://site.test/public-site-api.openapi.json";
        let mut public = route(url, 200, &doc.to_string());
        public
            .headers
            .push(("RateLimit".into(), r#""docs";r=19;t=9"#.into()));
        let site = MockSite::new(vec![
            route(START, 200, "<p>Docs</p>"),
            route("https://site.test/openapi.json", 200, old),
            public,
        ]);
        let net = run(&site, &AuditOptions::offline(), START);
        assert_eq!(
            net.contract_issues,
            std::collections::BTreeSet::from(["AGENT_ASYNC_TRACKING", "AGENT_REPLAY_REVIEW"])
        );
        let fact = net.well_known.iter().find(|p| p.url == url).unwrap();
        assert!(fact.bytes > fact.body_prefix.len());
        let missing = MockSite::new(vec![route(url, 200, r#"{"openapi":"3.1.0","paths":{}}"#)]);
        assert!(run(&missing, &AuditOptions::offline(), START)
            .contract_issues
            .contains("AGENT_RATE_LIMIT_REVIEW"));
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
        // Three GET queries for each of the two GraphQL paths, and the eleven fixed paths.
        assert_eq!(facts.api_probes.len(), 17);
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

    const JSONLD_HTML: &str = r#"<html><head><title>T</title>
        <script type="application/ld+json">{"@context":"https://schema.org","@graph":[{"@type":"Organization"},{"@type":["WebPage","Article"]}]}</script>
        </head><body><p>x</p></body></html>"#;

    #[test]
    fn ua_variant_reads_the_jsonld_types_of_its_body() {
        let site = MockSite::new(vec![route(START, 200, JSONLD_HTML)]);
        let facts = run(&site, &AuditOptions::offline(), START);
        let chrome = facts
            .ua_variants
            .iter()
            .find(|v| v.agent == "Desktop Chrome")
            .expect("variant");
        assert_eq!(
            chrome.jsonld_types,
            vec!["Organization", "WebPage", "Article"]
        );
    }

    #[test]
    fn ua_variant_has_no_jsonld_types_without_json_ld() {
        let site = MockSite::new(vec![route(START, 200, "<html><body>plain</body></html>")]);
        let facts = run(&site, &AuditOptions::offline(), START);
        assert!(facts.ua_variants.iter().all(|v| v.jsonld_types.is_empty()));
    }

    #[test]
    fn manifest_icons_colours_and_content_type_are_filled() {
        let html = r#"<html><head><link rel="manifest" href="/site.webmanifest"></head></html>"#;
        let manifest = r##"{"name":"S","icons":[{"src":"a.png","sizes":"192x192","purpose":"any"},{"src":"b.png","sizes":"512x512","purpose":"maskable"},{"src":"c.png"}],"theme_color":"#112233","background_color":"#ffffff"}"##;
        let mut m = route("https://site.test/site.webmanifest", 200, manifest);
        m.headers = vec![(
            "Content-Type".to_string(),
            "application/manifest+json".to_string(),
        )];
        let site = MockSite::new(vec![route(START, 200, html), m]);
        let facts = run(&site, &AuditOptions::offline(), START);
        let manifest = facts.manifest.expect("manifest");
        assert_eq!(
            manifest.content_type.as_deref(),
            Some("application/manifest+json")
        );
        assert_eq!(manifest.icon_sizes, vec!["192x192", "512x512"]);
        assert_eq!(manifest.icon_purposes, vec!["any", "maskable"]);
        assert_eq!(manifest.theme_color.as_deref(), Some("#112233"));
        assert_eq!(manifest.background_color.as_deref(), Some("#ffffff"));
        assert!(manifest.parse_error.is_none());
    }

    #[test]
    fn manifest_without_icons_or_colours_leaves_them_empty() {
        let html = r#"<html><head><link rel="manifest" href="/site.webmanifest"></head></html>"#;
        let site = MockSite::new(vec![
            route(START, 200, html),
            route("https://site.test/site.webmanifest", 200, r#"{"name":"S"}"#),
        ]);
        let facts = run(&site, &AuditOptions::offline(), START);
        let manifest = facts.manifest.expect("manifest");
        assert!(manifest.icon_sizes.is_empty());
        assert!(manifest.icon_purposes.is_empty());
        assert!(manifest.theme_color.is_none() && manifest.background_color.is_none());
    }

    #[test]
    fn manifest_body_that_is_not_json_records_a_parse_error() {
        let html = r#"<html><head><link rel="manifest" href="/site.webmanifest"></head></html>"#;
        let site = MockSite::new(vec![
            route(START, 200, html),
            route(
                "https://site.test/site.webmanifest",
                200,
                "<html>not json</html>",
            ),
        ]);
        let facts = run(&site, &AuditOptions::offline(), START);
        let parse_error = facts.manifest.expect("manifest").parse_error;
        assert!(parse_error.is_some_and(|e| e.contains("not valid JSON")));
    }

    #[test]
    fn graphql_queries_are_typename_introspection_and_get_mutation() {
        let site = MockSite::new(Vec::new());
        let facts = run(&site, &AuditOptions::offline(), START);
        let find = |probe: &str| {
            facts
                .api_probes
                .iter()
                .find(|p| p.probe == probe)
                .map(|p| p.url.clone())
        };
        assert_eq!(
            find("graphql-typename").as_deref(),
            Some("https://site.test/graphql?query=%7B__typename%7D")
        );
        assert_eq!(
            find("graphql-introspection").as_deref(),
            Some("https://site.test/graphql?query=%7B__schema%7Btypes%7Bname%7D%7D%7D")
        );
        assert!(facts.api_probes.iter().any(|p| p.url
            == "https://site.test/api/graphql?query=mutation%7B__typename%7D"
            && p.probe == "graphql-get-mutation"));
        assert!(facts
            .api_probes
            .iter()
            .all(|p| !p.url.contains("INTROSPECTION")));
        assert_eq!(facts.api_probes.len(), 17);
    }

    #[test]
    fn graphql_get_mutation_probe_is_absent_when_api_probes_are_off() {
        let site = MockSite::new(Vec::new());
        let mut options = AuditOptions::offline();
        options.api_probes = false;
        let facts = run(&site, &options, START);
        assert!(facts
            .api_probes
            .iter()
            .all(|p| p.probe != "graphql-get-mutation"));
        assert!(facts.api_probes.is_empty());
    }

    #[test]
    fn admin_paths_named_in_the_page_are_probed_without_credentials() {
        let html = r#"<html><body><a href="/admin/panel">admin</a><a href="/about">about</a>
            <script>fetch("/internal/stats")</script></body></html>"#;
        let site = MockSite::new(vec![
            route(START, 200, html),
            route("https://site.test/admin/panel", 200, r#"{"users":[]}"#),
        ]);
        let facts = run(&site, &AuditOptions::offline(), START);
        let admin: Vec<&ApiProbeFact> = facts
            .api_probes
            .iter()
            .filter(|p| p.probe == "admin-path")
            .collect();
        assert_eq!(admin.len(), 2);
        let panel = admin
            .iter()
            .find(|p| p.url == "https://site.test/admin/panel")
            .expect("panel probed");
        assert_eq!(panel.status, 200);
        assert!(panel.looks_like_json);
        assert_eq!(panel.body_prefix, r#"{"users":[]}"#);
        assert!(admin
            .iter()
            .any(|p| p.url == "https://site.test/internal/stats"));
        assert!(admin.iter().all(|p| !p.url.ends_with("/about")));
    }

    #[test]
    fn no_admin_probe_without_an_admin_path_in_the_page() {
        let site = MockSite::new(vec![route(
            START,
            200,
            "<html><a href=\"/blog\">b</a></html>",
        )]);
        let facts = run(&site, &AuditOptions::offline(), START);
        assert!(facts.api_probes.iter().all(|p| p.probe != "admin-path"));
    }

    /// Standard unpadded base64url, for building a test JWT payload.
    fn b64url(bytes: &[u8]) -> String {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            for i in 0..=chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            }
        }
        out
    }

    fn jwt(role: &str) -> String {
        let payload = b64url(format!(r#"{{"role":"{role}","iss":"supabase"}}"#).as_bytes());
        format!("eyJhbGciOiJIUzI1NiJ9.{payload}.c2ln")
    }

    /// Runs `supabase_probe_with` against `site` with live probes on.
    fn supabase_run(
        site: &MockSite,
        pages: &[crate::seo_audit::CrawledPage],
        guard: &dyn Fn(&str) -> Result<(), String>,
    ) -> Option<SupabaseFact> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let options = AuditOptions {
            live_network: true,
            ..AuditOptions::offline()
        };
        let cx = ProbeCx {
            max_pages: 50,
            rt: rt.handle(),
            backend: site,
            start: START,
            origin: ORIGIN,
            options: &options,
        };
        let mut budget = request::Budget::default();
        backend::supabase_probe_with(&cx, &mut budget, pages, guard)
    }

    fn page_with(html: &str) -> crate::seo_audit::CrawledPage {
        crate::seo_audit::CrawledPage {
            final_url: None,
            url: START.to_string(),
            status: 200,
            analysis: Default::default(),
            html: html.to_string(),
            headers: Vec::new(),
            fetch_ms: 0,
            ..Default::default()
        }
    }

    #[test]
    fn supabase_tables_are_read_with_the_anon_key_and_the_key_is_not_stored() {
        let key = jwt("anon");
        let html = format!(
            r#"<script>const url = "https://abc-123.supabase.co"; const key = "{key}";
               db.from('posts').select(); db.from("users").select();</script>"#
        );
        let site = MockSite::new(vec![
            route(
                "https://abc-123.supabase.co/rest/v1/posts?select=*&limit=1",
                200,
                r#"[{"id":1}]"#,
            ),
            route(
                "https://abc-123.supabase.co/rest/v1/users?select=*&limit=1",
                200,
                "[]",
            ),
        ]);
        let fact = supabase_run(&site, &[page_with(&html)], &|_| Ok(())).expect("supabase");
        assert_eq!(fact.project_url, "https://abc-123.supabase.co");
        assert!(fact.anon_key_found);
        assert_eq!(
            fact.tables_probed,
            vec![
                ("posts".to_string(), 200, true),
                ("users".to_string(), 200, false),
            ]
        );
        assert!(!format!("{fact:?}").contains(&key), "the key is not stored");
    }

    #[test]
    fn supabase_guard_refusal_sends_no_request() {
        let html = format!(
            r#"<script>const u = "https://abc-123.supabase.co"; const k = "{}"; db.from('posts')</script>"#,
            jwt("anon")
        );
        let site = MockSite::new(Vec::new());
        let fact = supabase_run(&site, &[page_with(&html)], &|_| Err("refused".to_string()))
            .expect("supabase");
        assert_eq!(fact.tables_probed, vec![("posts".to_string(), 0, false)]);
        assert_eq!(site.requests.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn supabase_is_none_without_a_service_or_anon_key() {
        let service = format!(
            r#"<script>const u = "https://abc-123.supabase.co"; const k = "{}";</script>"#,
            jwt("service_role")
        );
        let site = MockSite::new(Vec::new());
        assert!(supabase_run(&site, &[page_with(&service)], &|_| Ok(())).is_none());
        let no_key = r#"<script>const u = "https://abc-123.supabase.co";</script>"#;
        assert!(supabase_run(&site, &[page_with(no_key)], &|_| Ok(())).is_none());
    }

    #[test]
    fn connect_and_server_time_split_and_protocol_are_derived() {
        assert_eq!(server_response_ms(120, 40), Some(80));
        assert_eq!(server_response_ms(10, 40), None);
        assert_eq!(protocol_from_alpn(Some("h2")), "h2");
        assert_eq!(protocol_from_alpn(Some("http/1.1")), "http/1.1");
        assert_eq!(protocol_from_alpn(None), "http/1.1");
    }

    #[test]
    fn connect_timing_and_protocol_are_empty_offline() {
        let site = MockSite::new(Vec::new());
        let facts = run(&site, &AuditOptions::offline(), START);
        assert!(facts.connect_ms.is_none());
        assert!(facts.server_response_ms.is_none());
        assert!(facts.protocol.is_none());
        assert!(facts.supabase.is_none());
    }

    #[test]
    fn agents_json_is_probed_as_a_well_known_document() {
        let site = MockSite::new(vec![route(
            "https://site.test/.well-known/agents.json",
            200,
            r#"{"agents":[]}"#,
        )]);
        let facts = run(&site, &AuditOptions::offline(), START);
        let agents = facts
            .well_known
            .iter()
            .find(|w| w.url == "https://site.test/.well-known/agents.json")
            .expect("probed");
        assert_eq!(agents.status, 200);
        assert!(agents.parses_as_json);
    }

    #[test]
    fn agents_json_is_probed_even_when_absent() {
        let site = MockSite::new(Vec::new());
        let facts = run(&site, &AuditOptions::offline(), START);
        let agents = facts
            .well_known
            .iter()
            .find(|w| w.url == "https://site.test/.well-known/agents.json")
            .expect("probed");
        assert_eq!(agents.status, 404);
    }
}
