//! `network_requests`: the page load as a list of requests, the main document first, then the
//! redirects that led to it and every subresource of this page. Times are milliseconds from
//! navigation start: the document starts at 0, its response headers come at `headers`, its body
//! ends at `end`, and every subresource starts after the headers (the asset probe's own clock).

use super::context::{
    gap, host_of, is_first_party, partial_gap, resolve, same_resource, url_key, walk, Ctx,
};
use super::{facts, Gap};
use super::{NetworkRequest, Priority, ResourceType};
use std::collections::{HashMap, HashSet};

/// The gap for subresources that have no response facts, as `(blocking, detail)`. Computed over the rest: the gap is
/// blocking only when the main document has no facts or more than a quarter of the subresources are missing.
pub(super) fn response_gap(
    unmatched: usize,
    total: usize,
    main_missing: bool,
    budget_exhausted: bool,
) -> Option<(bool, String)> {
    if unmatched == 0 {
        return None;
    }
    let reason = if budget_exhausted {
        "the asset probe budget ran out before they were probed"
    } else {
        "the asset probe did not return facts for their URLs"
    };
    let detail = format!(
        "{unmatched} of {total} subresource(s) of this page are left out, because {reason}; \
         the other requests are computed as measured"
    );
    Some((main_missing || unmatched * 4 > total, detail))
}

/// Where the document sits on the navigation clock.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct DocTiming {
    /// Response headers of the main document (0 when unknown, then the fetch end).
    pub headers: f64,
    /// End of the main document's body, and the origin of the render clock.
    pub end: f64,
}

/// Third-party entities by host suffix. The first match wins, so longer suffixes come first.
const ENTITIES: &[(&str, &str)] = &[
    ("google-analytics.com", "Google Analytics"),
    ("analytics.google.com", "Google Analytics"),
    ("googletagmanager.com", "Google Tag Manager"),
    ("fonts.googleapis.com", "Google Fonts"),
    ("fonts.gstatic.com", "Google Fonts"),
    ("googlesyndication.com", "Google Ads"),
    ("doubleclick.net", "Google Ads"),
    ("facebook.net", "Facebook"),
    ("facebook.com", "Facebook"),
    ("fbcdn.net", "Facebook"),
    ("youtube.com", "YouTube"),
    ("ytimg.com", "YouTube"),
    ("youtube-nocookie.com", "YouTube"),
    ("cdnjs.cloudflare.com", "cdnjs"),
    ("cdnjs.com", "cdnjs"),
    ("cloudflareinsights.com", "Cloudflare"),
    ("cloudflare.com", "Cloudflare"),
    ("jsdelivr.net", "jsDelivr"),
    ("unpkg.com", "unpkg"),
    ("hotjar.com", "Hotjar"),
    ("hotjar.io", "Hotjar"),
    ("js.stripe.com", "Stripe"),
    ("stripe.com", "Stripe"),
    ("stripe.network", "Stripe"),
    ("intercom.io", "Intercom"),
    ("intercomcdn.com", "Intercom"),
    ("hs-scripts.com", "HubSpot"),
    ("hubspot.com", "HubSpot"),
    ("segment.com", "Segment"),
    ("typekit.net", "Adobe Fonts"),
    ("clarity.ms", "Microsoft Clarity"),
    ("twimg.com", "X (Twitter)"),
    ("licdn.com", "LinkedIn"),
    ("linkedin.com", "LinkedIn"),
];

/// The third-party entity a host belongs to, when the table knows it.
pub(super) fn entity_of(url: &str) -> Option<String> {
    let host = host_of(url)?;
    ENTITIES
        .iter()
        .find(|(suffix, _)| host == *suffix || host.ends_with(&format!(".{suffix}")))
        .map(|(_, name)| (*name).to_string())
}

/// A subresource this page refers to, before its response facts are looked up.
#[derive(Clone)]
struct Cand {
    url: String,
    /// Lighthouse-style kind: `stylesheet`, `script`, `image`, `font`, `icon`, `iframe`, `video`,
    /// `audio`, `manifest`, `preload` or `other`.
    kind: &'static str,
    in_head: bool,
    media: Option<String>,
    is_async: bool,
    is_defer: bool,
    is_module: bool,
    fetchpriority: Option<String>,
    /// Declared by a `<link rel=preload>` (or `modulepreload`), with its `as` value.
    preload_as: Option<String>,
    /// The stylesheet that named this URL (an `@import` or a font face).
    initiator_url: Option<String>,
    /// The page's own markup named it (not only a stylesheet or a script).
    from_markup: bool,
}

impl Cand {
    fn new(url: String, kind: &'static str) -> Self {
        Self {
            url,
            kind,
            in_head: false,
            media: None,
            is_async: false,
            is_defer: false,
            is_module: false,
            fetchpriority: None,
            preload_as: None,
            initiator_url: None,
            from_markup: false,
        }
    }
}

/// The document's request and its timing, and every subresource request of the page.
pub(super) fn network_requests(
    cx: &Ctx<'_>,
    gaps: &mut Vec<Gap>,
) -> (Vec<NetworkRequest>, DocTiming) {
    let main_url = cx.main_url().to_string();
    let doc = document_timing(cx, gaps);
    let mut out: Vec<NetworkRequest> = Vec::new();
    let mut index_by_key: HashMap<String, usize> = HashMap::new();

    // Redirects that led to the document: one request per 3xx hop of this page's chain. Hop
    // timing is not measured, so every hop sits at 0 ms.
    let hops: Vec<(String, u16)> = cx
        .linkscan
        .chains
        .iter()
        .find(|c| same_resource(&c.start, &cx.page.url))
        .map(|c| {
            c.hops
                .iter()
                .filter(|h| h.kind == "http" && (300..400).contains(&h.status))
                .map(|h| (h.url.clone(), h.status))
                .collect()
        })
        .unwrap_or_default();
    if !hops.is_empty() {
        gap(
            gaps,
            facts::REDIRECT_TIMING,
            "redirect hops are not timed and carry no protocol, so each hop starts and ends at 0 ms",
        );
    }
    for (hop, status) in &hops {
        let id = out.len();
        out.push(NetworkRequest {
            id,
            url: hop.clone(),
            resource_type: ResourceType::Document,
            status: *status,
            priority: Priority::VeryHigh,
            is_secure: hop.starts_with("https://"),
            initiator_type: "redirect",
            first_party: is_first_party(hop, &main_url),
            entity: entity_of(hop),
            ..NetworkRequest::default()
        });
        index_by_key.insert(url_key(hop), id);
    }

    // The main document. Each hop redirects to the next request, the last to the document.
    let doc_id = out.len();
    for (i, hop) in out.iter_mut().enumerate().take(doc_id) {
        hop.redirect_destination = Some(i + 1);
    }
    out.push(main_document(cx, doc_id, doc));
    index_by_key.insert(url_key(&main_url), doc_id);

    // Subresources of this page, each with the response facts its URL has in the asset probe.
    let candidates = candidates(cx);
    let asset_by_key: HashMap<String, usize> = cx
        .linkscan
        .assets
        .iter()
        .enumerate()
        .map(|(i, a)| (url_key(&a.url), i))
        .collect();
    let lcp_src = lcp_image_src(cx).map(|s| url_key(&s));
    let injected: HashSet<String> = cx
        .render
        .map(|r| {
            r.script_requests
                .iter()
                .filter(|s| s.kind == "dynamic-script" || s.kind == "dynamic-image")
                .filter_map(|s| resolve(&cx.base, &s.url).map(|u| url_key(&u)))
                .collect()
        })
        .unwrap_or_default();
    let mut unmatched = 0usize;
    let mut no_timing = 0usize;
    let mut redirected = 0usize;
    let mut injected_listed = false;
    let mut timing_known_any = false;
    for cand in &candidates {
        let key = url_key(&cand.url);
        let Some(&ai) = asset_by_key.get(&key) else {
            unmatched += 1;
            continue;
        };
        let asset = &cx.linkscan.assets[ai];
        if asset.hops > 0 {
            redirected += 1;
        }
        let id = out.len();
        let kind = cand.kind;
        let resource_type = resource_type_of(kind);
        let mut req = NetworkRequest {
            id,
            url: cand.url.clone(),
            resource_type,
            status: asset.status,
            failed: asset.status == 0,
            mime_type: asset
                .content_type
                .as_deref()
                .map(|c| c.split(';').next().unwrap_or("").trim().to_string())
                .filter(|c| !c.is_empty()),
            protocol: asset.protocol.clone(),
            is_secure: cand.url.starts_with("https://") || cand.url.starts_with("wss://"),
            transfer_size: asset.content_length.unwrap_or(asset.body_bytes),
            resource_size: asset.body_bytes,
            response_headers: asset.headers.clone(),
            first_party: is_first_party(&cand.url, &main_url),
            entity: entity_of(&cand.url),
            ..NetworkRequest::default()
        };
        if asset.status == 0 {
            req.transfer_size = 0;
            req.resource_size = 0;
        }
        // Times: the asset probe's clock, placed after the document's headers.
        let (start, headers, end) = match asset.start_ms {
            Some(s) => {
                timing_known_any = true;
                let start = doc.headers + s.max(0.0);
                let end = match asset.duration_ms {
                    Some(d) => start + d.max(0.0),
                    None => start,
                };
                let headers = match asset.ttfb_ms {
                    Some(t) => (start + t.max(0.0)).min(end),
                    None => end,
                };
                (start, headers, end)
            }
            None => {
                no_timing += 1;
                (doc.end, doc.end, doc.end)
            }
        };
        req.start_ms = start;
        req.response_headers_ms = headers;
        req.end_ms = end;
        req.priority = priority_of(cand, kind, lcp_src.as_deref() == Some(key.as_str()));
        req.render_blocking = render_blocking_of(cx, cand);
        req.initiator_type = initiator_type_of(cand, injected.contains(&key));
        req.initiator = match &cand.initiator_url {
            Some(init) => index_by_key.get(&url_key(init)).copied().or(Some(doc_id)),
            None if req.initiator_type == "script" => None,
            None => Some(doc_id),
        };
        if req.initiator_type == "script" && !injected_listed {
            injected_listed = true;
            gap(
                gaps,
                facts::SCRIPT_INITIATOR,
                "script-injected requests do not name the script that made them",
            );
        }
        index_by_key.insert(key, id);
        out.push(req);
    }

    if let Some((blocking, detail)) = response_gap(
        unmatched,
        candidates.len(),
        cx.page.html.is_empty(),
        cx.linkscan.budget_exhausted,
    ) {
        if blocking {
            gap(gaps, facts::RESPONSE_FACTS, &detail);
        } else {
            partial_gap(gaps, facts::RESPONSE_FACTS, &detail);
        }
    }
    if no_timing > 0 {
        gap(
            gaps,
            facts::SUBRESOURCE_TIMING,
            &format!("{no_timing} subresource(s) have no timing (the asset probe budget ran out before them)"),
        );
    }
    if !timing_known_any && out.len() > 1 {
        gap(gaps, facts::START_TIMES, "no subresource has a start time");
    }
    if redirected > 0 {
        gap(
            gaps,
            facts::REDIRECT_HOPS,
            &format!(
                "{redirected} subresource(s) redirected, and their hops are not listed as requests"
            ),
        );
    }
    let fetches = cx
        .render
        .map(|r| {
            r.script_requests
                .iter()
                .filter(|s| matches!(s.kind, "fetch" | "xhr" | "beacon"))
                .count()
        })
        .unwrap_or(0);
    if fetches > 0 {
        gap(
            gaps,
            facts::SCRIPT_FETCHES,
            &format!("{fetches} script fetch, XHR or beacon request(s) have no status or timing, so they are not listed"),
        );
    }
    gap(
        gaps,
        facts::CONNECTION_REUSE,
        "connection reuse and the disk cache are not recorded, so connection_reused and from_cache read false",
    );
    gap(
        gaps,
        facts::RESPONSE_HEAD,
        "the native backend reports no response-head time for subresources, so response headers end with the response",
    );
    (out, doc)
}

/// The document's timing: its headers from the time to first byte, its end from the fetch.
fn document_timing(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> DocTiming {
    let end = cx.page.fetch_ms as f64;
    let ttfb = cx
        .page
        .ttfb_ms
        .or(if cx.is_start_page() {
            cx.net.ttfb_ms
        } else {
            None
        })
        .map(|t| t as f64);
    match ttfb {
        Some(t) => DocTiming {
            headers: t.min(end),
            end,
        },
        None => {
            gap(
                gaps,
                facts::TTFB,
                "the document's time to first byte is not measured for this page, so response headers end with the fetch",
            );
            DocTiming { headers: end, end }
        }
    }
}

/// The server's own response time of the main document: the time to the response head less the
/// connection setup (Lighthouse's serverResponseTime measures from the request being sent). The
/// connect time is known only for the start page; elsewhere the head time is used as measured.
/// None when no time to the head was measured.
fn server_response(cx: &Ctx<'_>, doc: DocTiming) -> Option<f64> {
    let measured = cx.page.ttfb_ms.is_some() || (cx.is_start_page() && cx.net.ttfb_ms.is_some());
    if !measured {
        return None;
    }
    let connect = if cx.is_start_page() {
        cx.net.connect_ms.unwrap_or(0) as f64
    } else {
        0.0
    };
    Some((doc.headers - connect).max(0.0))
}

/// The main document's request, timed from navigation start.
fn main_document(cx: &Ctx<'_>, id: usize, doc: DocTiming) -> NetworkRequest {
    let main_url = cx.main_url().to_string();
    let body_len = cx.page.html.len() as u64;
    NetworkRequest {
        id,
        url: main_url.clone(),
        resource_type: ResourceType::Document,
        status: cx.page.status,
        failed: cx.page.status == 0,
        mime_type: header_value(&cx.page.headers, "content-type")
            .map(|c| c.split(';').next().unwrap_or("").trim().to_string()),
        protocol: cx.page.protocol.clone(),
        priority: Priority::VeryHigh,
        is_secure: main_url.starts_with("https://"),
        transfer_size: body_len,
        resource_size: body_len,
        start_ms: 0.0,
        response_headers_ms: doc.headers,
        end_ms: doc.end,
        server_response_ms: server_response(cx, doc),
        initiator_type: "other",
        response_headers: cx.page.headers.clone(),
        first_party: true,
        entity: None,
        ..NetworkRequest::default()
    }
}

fn header_value<'h>(headers: &'h [(String, String)], name: &str) -> Option<&'h str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn resource_type_of(kind: &str) -> ResourceType {
    match kind {
        "stylesheet" => ResourceType::Stylesheet,
        "script" => ResourceType::Script,
        "image" | "icon" => ResourceType::Image,
        "font" => ResourceType::Font,
        "iframe" => ResourceType::Document,
        "video" | "audio" => ResourceType::Media,
        "manifest" => ResourceType::Manifest,
        _ => ResourceType::Other,
    }
}

/// Chrome's priority: a document and a render-blocking stylesheet are very high, a parser-blocking
/// script and a font are high, an async or deferred script and an icon are low, and an image is
/// low unless it is the LCP image or fetchpriority says high.
fn priority_of(cand: &Cand, kind: &str, is_lcp: bool) -> Priority {
    match cand.fetchpriority.as_deref() {
        Some("high") if kind != "stylesheet" => return Priority::High,
        Some("low") if kind != "stylesheet" => return Priority::Low,
        _ => {}
    }
    if let Some(as_attr) = cand.preload_as.as_deref() {
        return match as_attr {
            "style" => Priority::VeryHigh,
            "script" | "font" | "image" => Priority::High,
            _ => Priority::Medium,
        };
    }
    match kind {
        "stylesheet" => Priority::VeryHigh,
        "script" => {
            if cand.is_async || cand.is_defer || cand.is_module {
                Priority::Low
            } else {
                Priority::High
            }
        }
        "font" => Priority::High,
        "image" if is_lcp => Priority::High,
        "image" | "icon" | "video" | "audio" => Priority::Low,
        "iframe" => Priority::Low,
        _ => Priority::Medium,
    }
}

/// A stylesheet is render-blocking when the layout facts say so, or when it is in the head with no
/// media query. A classic script without async or defer blocks the parser.
fn render_blocking_of(cx: &Ctx<'_>, cand: &Cand) -> bool {
    match cand.kind {
        "stylesheet" => {
            if let Some(sheet) = cx.layout.and_then(|l| {
                l.stylesheets
                    .iter()
                    .find(|s| same_resource(&s.url, &cand.url))
            }) {
                return sheet.render_blocking;
            }
            cand.in_head && cand.media.as_deref().is_none_or(|m| m.trim().is_empty())
        }
        "script" => !(cand.is_async || cand.is_defer || cand.is_module),
        _ => false,
    }
}

fn initiator_type_of(cand: &Cand, injected: bool) -> &'static str {
    if injected {
        "script"
    } else if cand.preload_as.is_some() {
        "preload"
    } else if cand.initiator_url.is_some() {
        "other"
    } else if cand.from_markup {
        "parser"
    } else {
        "other"
    }
}

/// The LCP image's source, from the layout's largest above-the-fold block at the emulated form
/// factor.
fn lcp_image_src(cx: &Ctx<'_>) -> Option<String> {
    let largest = if cx.mobile() {
        cx.layout.and_then(|l| l.largest_above_fold_mobile.as_ref())
    } else {
        cx.layout
            .and_then(|l| l.largest_above_fold_desktop.as_ref())
    };
    largest
        .filter(|l| l.kind == "image")
        .and_then(|l| l.src.clone())
}

/// Every subresource this page names, in document order, deduplicated by URL: the served markup
/// (or the rendered DOM), the stylesheets and their imports, the images the layout placed, the
/// scripts the engine ran, and the fonts the page's stylesheets name.
fn candidates(cx: &Ctx<'_>) -> Vec<Cand> {
    let mut out: Vec<Cand> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let base = cx.base.clone();
    let mut add = |out: &mut Vec<Cand>, c: Cand| {
        let key = url_key(&c.url);
        // Only http(s) URLs cross the network. A `data:` icon or `blob:` source is never probed,
        // so listing it would count as a subresource with no facts.
        let fetchable = c.url.starts_with("http://") || c.url.starts_with("https://");
        if fetchable && seen.insert(key) {
            out.push(c);
        }
    };

    for visit in walk(&cx.dom) {
        let Some(el) = cx.dom.elements.get(visit.idx) else {
            continue;
        };
        let tag = el.local_name().to_ascii_lowercase();
        let attr = |n: &str| el.attr(n).map(str::to_string);
        let mut cand = match tag.as_str() {
            "link" => {
                let rel = attr("rel").unwrap_or_default().to_ascii_lowercase();
                let tokens: Vec<&str> = rel.split_ascii_whitespace().collect();
                let href = attr("href").and_then(|h| resolve(&base, &h));
                let Some(href) = href else { continue };
                if tokens.contains(&"stylesheet") {
                    Cand::new(href, "stylesheet")
                } else if tokens.contains(&"preload") || tokens.contains(&"modulepreload") {
                    let as_attr = attr("as")
                        .map(|a| a.trim().to_ascii_lowercase())
                        .unwrap_or_default();
                    let kind = match as_attr.as_str() {
                        "style" => "stylesheet",
                        "script" => "script",
                        "font" => "font",
                        "image" => "image",
                        _ => "other",
                    };
                    let mut c = Cand::new(href, kind);
                    c.preload_as = Some(as_attr);
                    c
                } else if tokens.contains(&"icon") {
                    Cand::new(href, "icon")
                } else if tokens.contains(&"manifest") {
                    Cand::new(href, "manifest")
                } else {
                    continue;
                }
            }
            "img" => {
                let Some(src) = attr("src").and_then(|s| resolve(&base, &s)) else {
                    continue;
                };
                if src.starts_with("data:") {
                    continue;
                }
                Cand::new(src, "image")
            }
            "iframe" => {
                let Some(src) = attr("src").and_then(|s| resolve(&base, &s)) else {
                    continue;
                };
                Cand::new(src, "iframe")
            }
            "video" | "audio" => {
                let Some(src) = attr("src").and_then(|s| resolve(&base, &s)) else {
                    continue;
                };
                Cand::new(src, if tag == "video" { "video" } else { "audio" })
            }
            _ => continue,
        };
        cand.in_head = visit.in_head;
        cand.media = attr("media");
        cand.fetchpriority = attr("fetchpriority").map(|f| f.trim().to_ascii_lowercase());
        cand.from_markup = true;
        add(&mut out, cand);
    }

    // Stylesheets from the layout, then their imports (initiated by the stylesheet).
    if let Some(layout) = cx.layout {
        for sheet in layout
            .stylesheets
            .iter()
            .filter(|s| !s.inline && !s.url.is_empty())
        {
            let mut c = Cand::new(sheet.url.clone(), "stylesheet");
            c.in_head = sheet.in_head;
            c.media = sheet.media.clone();
            add(&mut out, c);
            for import in &sheet.imports {
                let mut i = Cand::new(import.clone(), "stylesheet");
                i.initiator_url = Some(sheet.url.clone());
                add(&mut out, i);
            }
        }
        for image in layout.images.iter().filter_map(|i| i.src.clone()) {
            if image.starts_with("data:") {
                continue;
            }
            add(&mut out, Cand::new(image, "image"));
        }
    }

    // Scripts of the page: the engine's list when it ran, the markup otherwise.
    for script in super::scripts::script_list(cx)
        .iter()
        .filter(|s| !s.inline && !s.url.is_empty())
    {
        let mut c = Cand::new(script.url.clone(), "script");
        c.is_async = script.is_async;
        c.is_defer = script.is_defer;
        c.is_module = script.is_module;
        c.in_head = script.in_head;
        c.from_markup = true;
        add(&mut out, c);
    }

    // Fonts: the font files the stylesheets of this page name, from the asset probe.
    let sheet_urls: HashSet<String> = out
        .iter()
        .filter(|c| c.kind == "stylesheet")
        .map(|c| url_key(&c.url))
        .collect();
    for asset in &cx.linkscan.assets {
        if asset.kind != "font" {
            continue;
        }
        let Some(init) = asset.initiator.as_ref() else {
            continue;
        };
        if sheet_urls.contains(&url_key(init)) {
            let mut c = Cand::new(asset.url.clone(), "font");
            c.initiator_url = Some(init.clone());
            add(&mut out, c);
        }
    }
    out
}

#[cfg(test)]
mod response_gap_tests {
    use super::response_gap;

    #[test]
    fn one_missing_subresource_out_of_many_is_only_a_warning() {
        let (blocking, detail) = response_gap(1, 12, false, false).expect("a gap");
        assert!(!blocking);
        assert!(detail.starts_with("1 of 12 subresource(s)"), "{detail}");
    }

    #[test]
    fn more_than_a_quarter_missing_blocks() {
        let (blocking, _) = response_gap(3, 12, false, false).expect("a gap");
        assert!(
            !blocking,
            "3 of 12 is exactly a quarter, which is not more than a quarter"
        );
        let (blocking, _) = response_gap(4, 12, false, false).expect("a gap");
        assert!(blocking);
    }

    #[test]
    fn a_main_document_without_facts_blocks() {
        let (blocking, _) = response_gap(1, 100, true, false).expect("a gap");
        assert!(blocking);
    }

    #[test]
    fn no_missing_subresource_is_no_gap() {
        assert!(response_gap(0, 3, false, false).is_none());
    }

    #[test]
    fn budget_is_named_only_when_it_ran_out() {
        let (_, detail) = response_gap(1, 3, false, true).expect("a gap");
        assert!(detail.contains("budget ran out"));
    }
}
