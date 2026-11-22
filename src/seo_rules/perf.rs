//! perf rules: static checks on the crawled HTML, the page's response headers and the start page's
//! probed subresources. Owned by one author at a time; see `seo_rules/mod.rs` for the contract.
//!
//! Not judged here: anything that needs a rendered page or a measured browser timing (LCP, CLS,
//! INP, FCP, unused code, console errors). Sizes come from `content-length` only, because requests
//! ask for identity encoding and probe bodies are capped at 64 KiB.

mod dom;

use std::collections::{BTreeMap, BTreeSet};

use super::{finding, header_of, is_ok, AssetKind, AssetProbe, Probe};
use crate::crawl_plan::{resolve, Robots};
use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use dom::{Doc, El};

/// Pairs of (incumbent rule id, our finding code) this family covers. Each code appears once,
/// because the coverage test requires unique codes. Incumbents that describe a check another
/// code already reports are listed in the family report, not here.
pub const COVERAGE: &[(&str, &str)] = &[
    ("seomator:cwv-ttfb", "PERF_TTFB_ESTIMATE"),
    ("seomator:perf-response-time", "PERF_RESPONSE_TIME_SLOW"),
    ("seomator:perf-dom-size", "PERF_DOM_LARGE"),
    ("squirrelscan:performance/dom-size", "PERF_DOM_DEEP"),
    ("squirrelscan:performance/dom-size", "PERF_DOM_WIDE"),
    ("seomator:perf-page-weight", "PERF_PAGE_WEIGHT_LARGE"),
    ("squirrelscan:performance/total-byte-weight", "PERF_ASSET_TOTAL_WEIGHT"),
    ("squirrelscan:performance/render-blocking", "PERF_RENDER_BLOCKING_HEAD"),
    ("seomator:perf-render-blocking", "PERF_BLOCKING_SCRIPT_HEAD"),
    ("squirrelscan:performance/critical-request-chains", "PERF_CSS_IMPORT_CHAIN"),
    ("seomator:perf-font-loading", "PERF_FONT_DISPLAY_MISSING"),
    ("squirrelscan:performance/font-loading", "PERF_GOOGLE_FONTS_NO_PRECONNECT"),
    ("squirrelscan:performance/font-delivery", "PERF_FONT_RENDER_BLOCKING"),
    ("squirrelscan:performance/preconnect", "PERF_PRECONNECT_MISSING"),
    ("seomator:perf-lazy-above-fold", "PERF_LAZY_ABOVE_FOLD"),
    ("squirrelscan:performance/carousel-hidden-eager", "PERF_CAROUSEL_HIDDEN_EAGER"),
    ("seomator:perf-lcp-hints", "PERF_LCP_NOT_PRELOADED"),
    ("squirrelscan:performance/lcp-fetchpriority", "PERF_LCP_NOT_PRIORITIZED"),
    ("seomator:perf-legacy-javascript", "PERF_LEGACY_POLYFILL"),
    ("squirrelscan:performance/legacy-js", "PERF_LEGACY_ES5_CODE"),
    ("seomator:perf-duplicate-js", "PERF_DUPLICATE_JS"),
    ("seomator:perf-video-for-animations", "PERF_GIF_ANIMATION"),
    ("seomator:perf-js-file-size", "PERF_INLINE_JS_LARGE"),
    ("squirrelscan:performance/js-file-size", "PERF_JS_FILE_LARGE"),
    ("squirrelscan:performance/inp-hints", "PERF_INP_BLOCKING_SCRIPTS"),
    ("squirrelscan:performance/inp-hints", "PERF_INP_THIRD_PARTY_SCRIPTS"),
    ("squirrelscan:performance/cls-hints", "PERF_IFRAME_NO_DIMENSIONS"),
    ("squirrelscan:performance/cls-hints", "PERF_IMAGE_NO_DIMENSIONS"),
    ("seomator:perf-cache-policy", "PERF_CACHE_HEADERS_MISSING"),
    ("seomator:perf-asset-cache-policy", "PERF_ASSET_CACHE_SHORT"),
    ("seomator:perf-image-encoding", "PERF_IMAGE_ENCODING"),
    ("squirrelscan:performance/css-file-size", "PERF_CSS_FILE_LARGE"),
    ("seomator:perf-minify-css", "PERF_UNMINIFIED_CSS"),
    ("seomator:perf-minify-js", "PERF_UNMINIFIED_JS"),
    ("seomator:perf-source-maps", "PERF_SOURCE_MAP_EXPOSED"),
    ("seomator:js-ssr-check", "JS_STATIC_CLIENT_RENDERED_SHELL"),
    ("seomator:js-document-write", "JS_STATIC_DOCUMENT_WRITE"),
    ("seomator:js-ajax-crawling-scheme", "JS_STATIC_HASHBANG_URL"),
    ("seomator:js-blocked-resources", "JS_STATIC_BLOCKED_RESOURCE"),
    ("seomator:js-failed-requests", "JS_STATIC_FAILED_SUBRESOURCE"),
    ("squirrelscan:performance/framework-data-payload", "PERF_FRAMEWORK_PAYLOAD"),
];

const CATEGORY: &str = "performance";
const KB: usize = 1024;

/// Third-party script hosts counted for INP. A partial list of common analytics, ads, chat and
/// monitoring hosts; the squirrelscan list is about twenty-five domains and was not published.
const INP_THIRD_PARTY: &[&str] = &[
    "googletagmanager.com", "google-analytics.com", "googleadservices.com", "doubleclick.net",
    "connect.facebook.net", "static.hotjar.com", "script.hotjar.com", "widget.intercom.io",
    "js.intercomcdn.com", "js.hs-scripts.com", "js.hsforms.net", "cdn.segment.com",
    "cdn.mxpnl.com", "js.sentry-cdn.com", "js-agent.newrelic.com", "bat.bing.com", "clarity.ms",
    "snap.licdn.com", "static.ads-twitter.com", "analytics.tiktok.com", "cdn.optimizely.com",
    "static.cloudflareinsights.com", "plausible.io", "pagead2.googlesyndication.com",
    "cdn.cookielaw.org", "widget.trustpilot.com", "c.amazon-adsystem.com",
];

/// CDN hosts that need a preconnect when a page loads from them (squirrelscan's list).
const CDN_HOSTS: &[&str] = &[
    "cdn.jsdelivr.net", "cdnjs.cloudflare.com", "unpkg.com", "fonts.googleapis.com",
    "fonts.gstatic.com", "ajax.googleapis.com", "code.jquery.com", "stackpath.bootstrapcdn.com",
    "maxcdn.bootstrapcdn.com", "cdn.cloudflare.com", "use.fontawesome.com", "kit.fontawesome.com",
    "cdn.tailwindcss.com",
];

/// Font stylesheet hosts whose render-blocking stylesheets are reported.
const FONT_HOSTS: &[&str] = &[
    "fonts.googleapis.com", "use.typekit.net", "p.typekit.net", "fast.fonts.net", "fast.fonts.com",
    "cloud.typography.com", "fonts.bunny.net", "use.fontawesome.com",
];

const POLYFILLS: &[&str] = &[
    "core-js", "regenerator-runtime", "babel-polyfill", "polyfill.io", "es5-shim", "es6-shim",
    "promise-polyfill", "fetch-polyfill", "whatwg-fetch", "@babel/runtime", "tslib",
];

/// Helper names that transpilers emit. Squirrelscan lists nine; these are the eight we know.
const ES5_SIGNATURES: &[&str] = &[
    "_classCallCheck", "_createClass", "_inherits", "_typeof", "__esModule", "__spreadArray",
    "__awaiter", "__generator",
];

const CAROUSEL_PREFIXES: &[&str] = &[
    "swiper", "splide", "glide__", "glide--", "slick", "flickity", "embla__", "keen-slider",
    "owl-carousel", "tns-",
];

/// Every code this family can emit. The tests check it against `COVERAGE` and the naming rule.
#[cfg(test)]
const CODES: &[&str] = &[
    "PERF_TTFB_ESTIMATE", "PERF_RESPONSE_TIME_SLOW", "PERF_DOM_LARGE", "PERF_DOM_DEEP",
    "PERF_DOM_WIDE", "PERF_PAGE_WEIGHT_LARGE", "PERF_ASSET_TOTAL_WEIGHT",
    "PERF_RENDER_BLOCKING_HEAD", "PERF_BLOCKING_SCRIPT_HEAD", "PERF_CSS_IMPORT_CHAIN",
    "PERF_FONT_DISPLAY_MISSING", "PERF_GOOGLE_FONTS_NO_PRECONNECT", "PERF_FONT_RENDER_BLOCKING",
    "PERF_PRECONNECT_MISSING", "PERF_LAZY_ABOVE_FOLD", "PERF_CAROUSEL_HIDDEN_EAGER",
    "PERF_LCP_NOT_PRELOADED", "PERF_LCP_NOT_PRIORITIZED", "PERF_LEGACY_POLYFILL",
    "PERF_LEGACY_ES5_CODE", "PERF_DUPLICATE_JS", "PERF_GIF_ANIMATION", "PERF_INLINE_JS_LARGE",
    "PERF_JS_FILE_LARGE", "PERF_INP_BLOCKING_SCRIPTS", "PERF_INP_THIRD_PARTY_SCRIPTS",
    "PERF_IFRAME_NO_DIMENSIONS", "PERF_IMAGE_NO_DIMENSIONS", "PERF_CACHE_HEADERS_MISSING",
    "PERF_ASSET_CACHE_SHORT", "PERF_IMAGE_ENCODING", "PERF_CSS_FILE_LARGE", "PERF_UNMINIFIED_CSS",
    "PERF_UNMINIFIED_JS", "PERF_SOURCE_MAP_EXPOSED", "PERF_FRAMEWORK_PAYLOAD",
    "JS_STATIC_CLIENT_RENDERED_SHELL", "JS_STATIC_DOCUMENT_WRITE", "JS_STATIC_HASHBANG_URL",
    "JS_STATIC_BLOCKED_RESOURCE", "JS_STATIC_FAILED_SUBRESOURCE",
];

/// Judge one crawled page. Start-page checks (probed subresources) run only when `is_start`.
pub fn page_checks(inputs: &SiteInputs, page: &CrawledPage, is_start: bool) -> Vec<Finding> {
    if !is_ok(page) {
        return Vec::new();
    }
    let doc = Doc::parse(&page.html);
    let url = Some(page.url.as_str());
    let mut out = Vec::new();

    timing(page, url, &mut out);
    dom_size(&doc, url, &mut out);
    if page.html.len() > 300 * KB {
        let kb = page.html.len() / KB;
        warn(&mut out, "PERF_PAGE_WEIGHT_LARGE", url, true, format!("HTML document is {kb} KB (over 300 KB)"));
    }
    head_blocking(&doc, url, &mut out);
    inp_scripts(&doc, page, url, &mut out);
    preconnect(&doc, page, url, &mut out);
    font_render_blocking(&doc, page, url, &mut out);
    lazy_and_carousel(&doc, url, &mut out);
    lcp(&doc, page, url, &mut out);
    scripts_and_media(&doc, page, url, &mut out);
    shell(&doc, page, url, &mut out);
    let inline_css: Vec<&str> = doc.els.iter().filter(|e| e.name == "style").map(|e| e.raw.as_str()).collect();
    css_checks(&inline_css, url, &mut out);
    if !has_cache_policy(&page.headers) {
        warn(&mut out, "PERF_CACHE_HEADERS_MISSING", url, true, "No Cache-Control or Expires header on the page".to_string());
    }
    if is_start {
        start_assets(inputs, page, &mut out);
    }
    out
}

/// Site-level checks: none. Every perf rule is judged per page or on the start page.
pub fn site_checks(_inputs: &SiteInputs) -> Vec<Finding> {
    Vec::new()
}

// ─────────────────────────────────────────────────────────────────────────────
// Helpers
// ─────────────────────────────────────────────────────────────────────────────

fn warn(out: &mut Vec<Finding>, code: &'static str, url: Option<&str>, penalized: bool, message: String) {
    out.push(finding(CATEGORY, code, SignalSeverity::Warn, message, url, penalized));
}

/// Up to `max` items, then "and N more".
fn list(items: &[String], max: usize) -> String {
    let shown = items.iter().take(max).cloned().collect::<Vec<_>>().join(", ");
    if items.len() > max {
        format!("{shown}, and {} more", items.len() - max)
    } else {
        shown
    }
}

fn host_of_url(url: &str) -> String {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .or_else(|| url.strip_prefix("//"))
        .unwrap_or(url);
    rest.split(['/', '?', '#', ':']).next().unwrap_or("").to_ascii_lowercase()
}

fn host_in(host: &str, hosts: &[&str]) -> bool {
    hosts
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// The path and query of an absolute URL, starting at the first `/` after the host.
fn path_of(url: &str) -> &str {
    let rest = url.find("://").map_or(url, |i| &url[i + 3..]);
    match rest.find('/') {
        Some(i) => &rest[i..],
        None => "/",
    }
}

fn without_query(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

fn src_of(e: &El) -> Option<&str> {
    e.attr("src").map(str::trim).filter(|s| !s.is_empty())
}

fn abs_attr(e: &El, attr: &str, base: &str) -> Option<String> {
    e.attr(attr)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|v| resolve(base, v))
}

fn rel_has(e: &El, token: &str) -> bool {
    e.attr("rel")
        .is_some_and(|r| r.split_ascii_whitespace().any(|t| t.eq_ignore_ascii_case(token)))
}

fn type_is_js(t: Option<&str>) -> bool {
    match t {
        None => true,
        Some(t) => matches!(
            t.trim().to_ascii_lowercase().as_str(),
            "" | "text/javascript" | "application/javascript" | "application/x-javascript"
                | "text/ecmascript" | "application/ecmascript"
        ),
    }
}

/// A classic script: runs in every browser, so it blocks parsing unless async or defer.
fn is_classic(e: &El) -> bool {
    !e.has("nomodule") && type_is_js(e.attr("type"))
}

fn is_blocking_script(e: &El) -> bool {
    e.name == "script" && src_of(e).is_some() && is_classic(e) && !e.has("async") && !e.has("defer")
}

fn is_blocking_css(e: &El) -> bool {
    e.name == "link"
        && rel_has(e, "stylesheet")
        && !e.attr("media").is_some_and(|m| m.trim().eq_ignore_ascii_case("print"))
        && !e.has("disabled")
}

fn dim(e: &El, attr: &str) -> Option<u32> {
    e.attr(attr).and_then(|v| v.trim().parse().ok())
}

/// Whether an attribute gives a size: present, non-empty and not `auto`.
fn has_dim(e: &El, attr: &str) -> bool {
    e.attr(attr).is_some_and(|v| {
        let v = v.trim();
        !v.is_empty() && !v.eq_ignore_ascii_case("auto")
    })
}

/// Both dimensions declared and the larger under 300 px.
fn small(e: &El) -> bool {
    matches!((dim(e, "width"), dim(e, "height")), (Some(w), Some(h)) if w.max(h) < 300)
}

fn hidden(e: &El, visibility: bool) -> bool {
    let style = e.style();
    e.attr("aria-hidden").is_some_and(|v| v.eq_ignore_ascii_case("true"))
        || e.has("hidden")
        || e.has("inert")
        || style.contains("display:none")
        || (visibility && style.contains("visibility:hidden"))
}

fn carousel(e: &El) -> bool {
    e.classes()
        .any(|c| c == "carousel" || c == "slideshow" || CAROUSEL_PREFIXES.iter().any(|p| c.starts_with(p)))
}

fn size(p: &Probe) -> Option<usize> {
    header_of(&p.headers, "content-length")?.trim().parse().ok()
}

fn ok_status(p: &Probe) -> bool {
    (200..300).contains(&p.status)
}

fn max_age(cache_control: &str) -> Option<u64> {
    cache_control
        .to_ascii_lowercase()
        .split(',')
        .map(str::trim)
        .find_map(|d| d.strip_prefix("max-age="))
        .and_then(|v| v.trim_matches('"').parse().ok())
}

/// A cache policy too short for a static asset: under an hour, or no-store.
fn short_cache(cache_control: Option<&str>) -> bool {
    cache_control.is_some_and(|c| {
        let lower = c.to_ascii_lowercase();
        lower.split(',').any(|d| d.trim() == "no-store") || max_age(&lower).is_some_and(|m| m < 3600)
    })
}

fn has_cache_policy(headers: &[(String, String)]) -> bool {
    header_of(headers, "cache-control").is_some() || header_of(headers, "expires").is_some()
}

/// The CSS with comments removed, lowercased.
fn strip_css_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        rest = match rest[i + 2..].find("*/") {
            Some(e) => &rest[i + 2 + e + 2..],
            None => "",
        };
    }
    out.push_str(rest);
    out.to_ascii_lowercase()
}

/// (family, has font-display) for each @font-face block. `css` must be lowercase.
fn font_faces(css: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = css[from..].find("@font-face") {
        let start = from + i;
        let Some(open) = css[start..].find('{') else {
            break;
        };
        let body_start = start + open + 1;
        let end = css[body_start..].find('}').map_or(css.len(), |e| body_start + e);
        let block = &css[body_start..end];
        let family = block
            .find("font-family:")
            .map(|f| {
                let v = &block[f + "font-family:".len()..];
                let v = &v[..v.find([';', '}']).unwrap_or(v.len())];
                v.trim().trim_matches(|c| c == '"' || c == '\'').to_string()
            })
            .filter(|f| !f.is_empty())
            .unwrap_or_else(|| "Unknown font".to_string());
        out.push((family, block.contains("font-display")));
        from = end;
    }
    out
}

/// Squirrelscan's four CSS signals: newlines, block comments, whitespace share, and selectors that
/// open a line. Any one of them marks the text as unminified.
fn unminified_css(t: &str) -> bool {
    let len = t.len();
    let newlines = t.bytes().filter(|&b| b == b'\n').count();
    let comments = t.matches("/*").count();
    let whitespace = t.bytes().filter(u8::is_ascii_whitespace).count();
    let openings = t
        .match_indices('{')
        .filter(|(i, _)| t[i + 1..].trim_start_matches([' ', '\t']).starts_with(['\n', '\r']))
        .count();
    newlines * 100 > len || comments > 3 || whitespace * 100 > len * 15 || openings > 10
}

/// Squirrelscan's JavaScript signals that can be read without parsing: newlines, comments,
/// surplus whitespace, and indented lines. Its variable and function-name signals are not used.
fn unminified_js(t: &str) -> bool {
    let len = t.len();
    let newlines = t.bytes().filter(|&b| b == b'\n').count();
    let comments = t.matches("/*").count();
    let (mut surplus, mut run) = (0usize, 0usize);
    for b in t.bytes() {
        if b.is_ascii_whitespace() {
            run += 1;
        } else {
            surplus += run.saturating_sub(1);
            run = 0;
        }
    }
    let indented = t.split('\n').skip(1).filter(|l| l.starts_with([' ', '\t'])).count();
    newlines * 200 > len || comments > 3 || surplus * 100 > len * 5 || indented * 200 > len
}

/// (name, version) of a script from its URL: unpkg and jsDelivr `name@version`, cdnjs
/// `/libs/name/version/`, or the file stem with a `-version` or `.version` suffix.
fn lib_name(url: &str) -> (String, String) {
    let path = path_of(without_query(url)).to_ascii_lowercase();
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if let Some(seg) = segs.iter().find(|s| s.contains('@') && !s.starts_with('@')) {
        let (name, version) = seg.split_once('@').unwrap_or((*seg, ""));
        if !name.is_empty() {
            return (name.to_string(), version.to_string());
        }
    }
    if let Some(i) = segs.iter().position(|s| *s == "libs") {
        if let Some(name) = segs.get(i + 1) {
            let version = segs.get(i + 2).copied().unwrap_or("");
            return (name.to_string(), version.to_string());
        }
    }
    let file = segs.last().copied().unwrap_or("");
    let stem = file
        .strip_suffix(".js")
        .or_else(|| file.strip_suffix(".mjs"))
        .unwrap_or(file);
    let stem = stem.strip_suffix(".min").unwrap_or(stem);
    let bytes = stem.as_bytes();
    let cut = (1..bytes.len())
        .find(|&i| (bytes[i] == b'-' || bytes[i] == b'.') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
        .unwrap_or(bytes.len());
    (
        stem[..cut].to_string(),
        stem[cut..].trim_start_matches(['-', '.']).to_string(),
    )
}

/// Inline script content that a browser executes (not JSON or template data).
fn is_executable_inline(e: &El) -> bool {
    e.name == "script"
        && src_of(e).is_none()
        && !e.attr("type").is_some_and(|t| {
            let t = t.to_ascii_lowercase();
            t.contains("json") || t.contains("template")
        })
}

/// Elements that take user input or embed other content, as counted for framework payloads.
fn is_control(e: &El) -> bool {
    match e.name.as_str() {
        "input" => !e.attr("type").is_some_and(|t| {
            matches!(t.to_ascii_lowercase().as_str(), "hidden" | "submit" | "button" | "image" | "reset")
        }),
        "select" | "textarea" | "canvas" | "video" | "audio" | "iframe" | "embed" | "object" | "dialog" => true,
        _ => e.attr("contenteditable").is_some_and(|v| v != "false"),
    }
}

/// Inline script text that writes framework state into the page.
fn framework_inline(raw: &str) -> bool {
    let l = raw.to_ascii_lowercase();
    l.contains("self.__next_f.push") || l.contains("window.__nuxt__") || l.contains("window.__remixcontext")
}

/// URLs an element stands for (src and srcset of an image, href and imagesrcset of a preload),
/// absolute and without query or fragment.
fn image_keys(e: &El, attr: &str, srcset: &str, base: &str) -> Vec<String> {
    let mut out: Vec<String> = e
        .attr(attr)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|v| resolve(base, v))
        .into_iter()
        .collect();
    if let Some(set) = e.attr(srcset) {
        out.extend(
            set.split(',')
                .filter_map(|c| c.split_ascii_whitespace().next())
                .filter_map(|u| resolve(base, u)),
        );
    }
    out.into_iter().map(|u| without_query(&u).to_string()).collect()
}

// ─────────────────────────────────────────────────────────────────────────────
// Page checks
// ─────────────────────────────────────────────────────────────────────────────

/// Full fetch time, which includes redirects and the body. It is not TTFB, so the TTFB finding is
/// an estimate and never changes a score.
fn timing(page: &CrawledPage, url: Option<&str>, out: &mut Vec<Finding>) {
    let ms = page.fetch_ms;
    if ms > 1000 {
        warn(out, "PERF_RESPONSE_TIME_SLOW", url, true, format!("Response took {ms} ms (over 1000 ms) for the full fetch, including redirects and body"));
    }
    if ms > 800 {
        warn(out, "PERF_TTFB_ESTIMATE", url, false, format!("Estimated TTFB {ms} ms (over 800 ms): this is the full fetch time, not a measured first byte"));
    }
}

fn dom_size(doc: &Doc, url: Option<&str>, out: &mut Vec<Finding>) {
    if !doc.has_body {
        return;
    }
    let body: Vec<&El> = doc.els.iter().filter(|e| e.in_body).collect();
    let nodes = body.iter().filter(|e| e.name != "body").count();
    let depth = body.iter().map(|e| e.depth).max().unwrap_or(0);
    let wide = body.iter().map(|e| e.children).max().unwrap_or(0);
    if nodes > 1500 {
        warn(out, "PERF_DOM_LARGE", url, true, format!("Large DOM: {nodes} elements in body (over 1500)"));
    }
    if depth > 32 {
        warn(out, "PERF_DOM_DEEP", url, true, format!("DOM depth {depth} levels (over 32), counting body as 1"));
    }
    if wide > 60 {
        warn(out, "PERF_DOM_WIDE", url, true, format!("An element has {wide} direct children (over 60)"));
    }
}

fn head_blocking(doc: &Doc, url: Option<&str>, out: &mut Vec<Finding>) {
    let scripts = doc.els.iter().filter(|e| e.in_head && is_blocking_script(e)).count();
    let styles = doc.els.iter().filter(|e| e.in_head && is_blocking_css(e)).count();
    if scripts + styles > 3 {
        warn(out, "PERF_RENDER_BLOCKING_HEAD", url, true, format!("{} render-blocking resources in head (over 3)", scripts + styles));
    }
    if scripts > 0 {
        warn(out, "PERF_BLOCKING_SCRIPT_HEAD", url, false, format!("{scripts} classic script(s) in head without async or defer"));
    }
}

fn inp_scripts(doc: &Doc, page: &CrawledPage, url: Option<&str>, out: &mut Vec<Finding>) {
    let external: Vec<&El> = doc.els.iter().filter(|e| e.name == "script" && src_of(e).is_some()).collect();
    let blocking = external
        .iter()
        .filter(|e| is_classic(e) && !e.has("async") && !e.has("defer"))
        .count();
    if blocking > 3 {
        warn(out, "PERF_INP_BLOCKING_SCRIPTS", url, false, format!("{blocking} classic scripts without async or defer (over 3)"));
    }
    let host = host_of_url(&page.url);
    let third: Vec<String> = external
        .iter()
        .filter_map(|e| abs_attr(e, "src", &page.url))
        .filter(|u| {
            let h = host_of_url(u);
            h != host && host_in(&h, INP_THIRD_PARTY)
        })
        .collect();
    if third.len() > 5 {
        warn(out, "PERF_INP_THIRD_PARTY_SCRIPTS", url, true, format!("{} third-party scripts may affect INP (over 5): {}", third.len(), list(&third, 5)));
    }
}

fn preconnect(doc: &Doc, page: &CrawledPage, url: Option<&str>, out: &mut Vec<Finding>) {
    let mut used = BTreeSet::new();
    let mut links = BTreeSet::new();
    let mut connected = BTreeSet::new();
    for e in &doc.els {
        let attr = match e.name.as_str() {
            "script" | "img" => "src",
            "link" => "href",
            _ => continue,
        };
        let Some(host) = abs_attr(e, attr, &page.url).map(|u| host_of_url(&u)) else {
            continue;
        };
        if e.name == "link" {
            links.insert(host.clone());
            if rel_has(e, "preconnect") {
                connected.insert(host);
                continue;
            }
        }
        if CDN_HOSTS.contains(&host.as_str()) {
            used.insert(host);
        }
    }
    // Google Fonts has its own finding, so it is left out here to avoid double-counting.
    let google = ["fonts.googleapis.com", "fonts.gstatic.com"];
    let missing: Vec<String> = used
        .iter()
        .filter(|h| !connected.contains(*h) && !google.contains(&h.as_str()))
        .cloned()
        .collect();
    if !missing.is_empty() {
        warn(out, "PERF_PRECONNECT_MISSING", url, true, format!("Missing preconnect for {} CDN(s): {}", missing.len(), list(&missing, 5)));
    }
    if links.contains("fonts.googleapis.com") && !google.iter().any(|g| connected.contains(*g)) {
        warn(out, "PERF_GOOGLE_FONTS_NO_PRECONNECT", url, true, "Google Fonts is used without a preconnect to fonts.gstatic.com".to_string());
    }
}

fn font_render_blocking(doc: &Doc, page: &CrawledPage, url: Option<&str>, out: &mut Vec<Finding>) {
    let hits: Vec<String> = doc
        .els
        .iter()
        .filter(|e| e.in_head && is_blocking_css(e))
        .filter_map(|e| abs_attr(e, "href", &page.url))
        .filter(|u| host_in(&host_of_url(u), FONT_HOSTS))
        .collect();
    if !hits.is_empty() {
        warn(out, "PERF_FONT_RENDER_BLOCKING", url, true, format!("{} render-blocking third-party font stylesheet(s) in head: {}", hits.len(), list(&hits, 5)));
    }
}

fn above_fold_skip(doc: &Doc, i: usize) -> bool {
    let Some(src) = src_of(&doc.els[i]) else {
        return true;
    };
    let lower = src.to_ascii_lowercase();
    if lower.starts_with("data:") || lower.contains("pixel") || lower.contains("spacer") {
        return true;
    }
    doc.chain(i, usize::MAX)
        .iter()
        .any(|&c| doc.els[c].name == "footer" || carousel(&doc.els[c]) || hidden(&doc.els[c], false))
}

fn lazy_and_carousel(doc: &Doc, url: Option<&str>, out: &mut Vec<Finding>) {
    let imgs: Vec<usize> = (0..doc.els.len()).filter(|&i| doc.els[i].name == "img").collect();
    let lazy: Vec<String> = imgs
        .iter()
        .filter(|&&i| !above_fold_skip(doc, i))
        .take(3)
        .filter(|&&i| doc.els[i].attr("loading").is_some_and(|v| v.eq_ignore_ascii_case("lazy")))
        .filter_map(|&i| src_of(&doc.els[i]).map(str::to_string))
        .collect();
    if !lazy.is_empty() {
        warn(out, "PERF_LAZY_ABOVE_FOLD", url, true, format!("{} above-fold image(s) with lazy loading: {}", lazy.len(), list(&lazy, 5)));
    }
    let eager: Vec<String> = imgs
        .iter()
        .filter(|&&i| {
            let e = &doc.els[i];
            let src = src_of(e).unwrap_or("data:");
            !e.attr("loading").is_some_and(|v| v.eq_ignore_ascii_case("lazy"))
                && !src.starts_with("data:")
                && {
                    let chain = doc.chain(i, 8);
                    chain.iter().any(|&c| carousel(&doc.els[c])) && chain.iter().any(|&c| hidden(&doc.els[c], true))
                }
        })
        .filter_map(|&i| src_of(&doc.els[i]).map(str::to_string))
        .collect();
    if !eager.is_empty() {
        warn(out, "PERF_CAROUSEL_HIDDEN_EAGER", url, true, format!("{} eagerly loaded image(s) in hidden carousel slides: {}", eager.len(), list(&eager, 5)));
    }
}

/// The LCP candidate finder shared by the hint and fetchpriority rules: an image with a src that is
/// not a pixel, spacer, icon or lazy image, not inside a header or nav, and not declared small.
fn lcp_eligible(doc: &Doc, i: usize) -> bool {
    let e = &doc.els[i];
    if e.name != "img" {
        return false;
    }
    let Some(src) = src_of(e) else {
        return false;
    };
    let lower = src.to_ascii_lowercase();
    if lower.starts_with("data:") || ["pixel", "spacer", "blank", "1x1", "tracking"].iter().any(|p| lower.contains(p)) {
        return false;
    }
    let path = without_query(&lower);
    if path.ends_with(".svg") || path.ends_with(".ico") || e.attr("loading").is_some_and(|v| v.eq_ignore_ascii_case("lazy")) {
        return false;
    }
    if doc.chain(i, usize::MAX).iter().any(|&c| matches!(doc.els[c].name.as_str(), "header" | "nav")) {
        return false;
    }
    !small(e)
}

fn lcp(doc: &Doc, page: &CrawledPage, url: Option<&str>, out: &mut Vec<Finding>) {
    let candidates: Vec<usize> = (0..doc.els.len()).filter(|&i| lcp_eligible(doc, i)).take(3).collect();
    let Some(&hero) = candidates.first() else {
        return;
    };
    let preloads: BTreeSet<String> = doc
        .els
        .iter()
        .filter(|e| e.name == "link" && rel_has(e, "preload") && e.attr("as").is_some_and(|a| a.eq_ignore_ascii_case("image")))
        .flat_map(|e| image_keys(e, "href", "imagesrcset", &page.url))
        .collect();
    let preloaded = |i: usize| image_keys(&doc.els[i], "src", "srcset", &page.url).iter().any(|k| preloads.contains(k));
    if !candidates.iter().any(|&i| preloaded(i)) {
        let src = src_of(&doc.els[hero]).unwrap_or_default();
        warn(out, "PERF_LCP_NOT_PRELOADED", url, true, format!("Likely LCP image {src} is loaded without a preload"));
    }
    if !preloaded(hero) && doc.els[hero].attr("fetchpriority") != Some("high") {
        let src = src_of(&doc.els[hero]).unwrap_or_default();
        warn(out, "PERF_LCP_NOT_PRIORITIZED", url, false, format!("Likely LCP image {src} is loaded eagerly without fetchpriority=\"high\" or a preload"));
    }
}

fn scripts_and_media(doc: &Doc, page: &CrawledPage, url: Option<&str>, out: &mut Vec<Finding>) {
    let mut polyfills: Vec<&str> = Vec::new();
    for e in doc.els.iter().filter(|e| e.name == "script") {
        if let Some(src) = src_of(e) {
            let lower = src.to_ascii_lowercase();
            polyfills.extend(POLYFILLS.iter().copied().filter(|p| lower.contains(p)).take(1));
        }
    }
    if !polyfills.is_empty() {
        warn(out, "PERF_LEGACY_POLYFILL", url, true, format!("{} legacy polyfill(s) loaded: {}", polyfills.len(), polyfills.join(", ")));
    }

    let inline: Vec<&El> = doc.els.iter().filter(|e| is_executable_inline(e)).collect();
    let es5: BTreeSet<&str> = inline
        .iter()
        .filter(|e| e.raw.len() >= 500)
        .flat_map(|e| ES5_SIGNATURES.iter().copied().filter(|s| e.raw.contains(s)))
        .collect();
    if !es5.is_empty() {
        let names: Vec<&str> = es5.into_iter().collect();
        warn(out, "PERF_LEGACY_ES5_CODE", url, false, format!("ES5 transpilation helpers in inline scripts: {}", names.join(", ")));
    }

    duplicate_js(doc, page, url, out);

    let gifs: Vec<String> = doc
        .els
        .iter()
        .filter(|e| e.name == "img" && src_of(e).is_some_and(|s| without_query(&s.to_ascii_lowercase()).ends_with(".gif")))
        .filter_map(|e| src_of(e).map(str::to_string))
        .collect();
    if !gifs.is_empty() {
        warn(out, "PERF_GIF_ANIMATION", url, false, format!("{} GIF image(s), which may be animated: {}", gifs.len(), list(&gifs, 5)));
    }

    let inline_bytes: usize = inline.iter().map(|e| e.raw.len()).sum();
    if inline_bytes > 150 * KB {
        warn(out, "PERF_INLINE_JS_LARGE", url, true, format!("Inline JavaScript totals {} KB (over 150 KB)", inline_bytes / KB));
    }

    let writes = inline.iter().filter(|e| e.raw.contains("document.write(") || e.raw.contains("document.writeln(")).count();
    if writes > 0 {
        warn(out, "JS_STATIC_DOCUMENT_WRITE", url, true, format!("{writes} inline script(s) call document.write()"));
    }

    let hashbang = doc
        .els
        .iter()
        .filter(|e| e.name == "a" && e.attr("href").is_some_and(|h| h.contains("#!")))
        .count();
    if hashbang > 0 {
        warn(out, "JS_STATIC_HASHBANG_URL", url, false, format!("{hashbang} link(s) use #! URLs, which Google no longer crawls"));
    }

    let header_map = header_of(&page.headers, "sourcemap").is_some() || header_of(&page.headers, "x-sourcemap").is_some();
    let inline_maps = doc
        .els
        .iter()
        .filter(|e| (e.name == "script" || e.name == "style") && e.raw.to_ascii_lowercase().contains("sourcemappingurl="))
        .count();
    if inline_maps > 0 || header_map {
        warn(out, "PERF_SOURCE_MAP_EXPOSED", url, true, format!("{} source map reference(s) in inline code or headers of the page", inline_maps + usize::from(header_map)));
    }

    let css_minify = doc.els.iter().filter(|e| e.name == "style" && e.raw.len() >= 2048 && unminified_css(&e.raw)).count();
    if css_minify > 0 {
        warn(out, "PERF_UNMINIFIED_CSS", url, true, format!("{css_minify} inline stylesheet(s) appear unminified"));
    }
    let js_minify = inline.iter().filter(|e| e.raw.len() >= 2048 && unminified_js(&e.raw)).count();
    if js_minify > 0 {
        warn(out, "PERF_UNMINIFIED_JS", url, true, format!("{js_minify} inline script(s) appear unminified"));
    }

    let frames: Vec<String> = doc
        .els
        .iter()
        .filter(|e| e.name == "iframe" && src_of(e).is_some() && (!has_dim(e, "width") || !has_dim(e, "height")))
        .filter_map(|e| src_of(e).map(str::to_string))
        .collect();
    if !frames.is_empty() {
        warn(out, "PERF_IFRAME_NO_DIMENSIONS", url, true, format!("{} iframe(s) without width or height: {}", frames.len(), list(&frames, 5)));
    }
    let unsized_images: Vec<String> = doc
        .els
        .iter()
        .filter(|e| {
            e.name == "img"
                && src_of(e).is_some_and(|s| !s.starts_with("data:"))
                && !has_dim(e, "width")
                && !has_dim(e, "height")
                && !{
                    let style = e.style();
                    style.contains("width") && style.contains("height")
                }
        })
        .filter_map(|e| src_of(e).map(str::to_string))
        .collect();
    if !unsized_images.is_empty() {
        warn(out, "PERF_IMAGE_NO_DIMENSIONS", url, false, format!("{} image(s) without width or height in static HTML: {}", unsized_images.len(), list(&unsized_images, 5)));
    }

    framework_payload(doc, url, out);
}

fn duplicate_js(doc: &Doc, page: &CrawledPage, url: Option<&str>, out: &mut Vec<Finding>) {
    let mut seen: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for e in doc.els.iter().filter(|e| e.name == "script") {
        let Some(abs) = abs_attr(e, "src", &page.url) else {
            continue;
        };
        let (name, version) = lib_name(&abs);
        if !name.is_empty() {
            seen.entry(name).or_default().push(version);
        }
    }
    let dupes: Vec<String> = seen
        .iter()
        .filter(|(_, v)| v.len() > 1)
        .map(|(name, versions)| {
            let mut distinct = versions.clone();
            distinct.sort();
            distinct.dedup();
            if distinct.len() > 1 {
                format!("{name} (versions: {})", distinct.join(", "))
            } else {
                format!("{name} ({}x)", versions.len())
            }
        })
        .collect();
    if !dupes.is_empty() {
        warn(out, "PERF_DUPLICATE_JS", url, true, format!("Libraries loaded more than once: {}", list(&dupes, 5)));
    }
}

fn framework_payload(doc: &Doc, url: Option<&str>, out: &mut Vec<Finding>) {
    let payload: usize = doc
        .els
        .iter()
        .filter(|e| e.name == "script")
        .filter(|e| {
            let id = e.attr("id").unwrap_or("");
            let ty = e.attr("type").unwrap_or("").to_ascii_lowercase();
            matches!(id, "__NEXT_DATA__" | "__NUXT_DATA__")
                || id.starts_with("__sveltekit")
                || ty == "qwik/json"
                || (src_of(e).is_none() && framework_inline(&e.raw))
        })
        .map(|e| e.raw.len())
        .sum();
    let text = doc.text_chars;
    let controls = doc.els.iter().filter(|e| is_control(e)).count();
    let buttons = doc.els.iter().filter(|e| e.name == "button").count();
    if payload >= 100 * KB && text >= 1024 && payload >= 20 * text && controls <= 5 && buttons <= 50 {
        warn(out, "PERF_FRAMEWORK_PAYLOAD", url, false, format!(
            "Framework state of {} KB against {text} characters of text (ratio {}x); the data repeats the page content",
            payload / KB,
            payload / text
        ));
    }
}

fn shell(doc: &Doc, page: &CrawledPage, url: Option<&str>, out: &mut Vec<Finding>) {
    let scripts = doc.els.iter().filter(|e| e.name == "script").count();
    if scripts > 0 && page.analysis.word_count < 50 {
        warn(out, "JS_STATIC_CLIENT_RENDERED_SHELL", url, false, format!(
            "Static HTML has {} words and {scripts} script(s): the content may be rendered by JavaScript (estimate)",
            page.analysis.word_count
        ));
    }
}

/// Checks over stylesheet text: font-display on each @font-face, and @import chains.
fn css_checks(texts: &[&str], url: Option<&str>, out: &mut Vec<Finding>) {
    let mut faces = Vec::new();
    let mut imports = 0;
    for t in texts {
        let css = strip_css_comments(t);
        imports += css.matches("@import").count();
        faces.extend(font_faces(&css));
    }
    let missing: Vec<String> = faces.iter().filter(|(_, d)| !d).map(|(f, _)| f.clone()).collect();
    if !missing.is_empty() {
        warn(out, "PERF_FONT_DISPLAY_MISSING", url, true, format!("{} font(s) without font-display: {}", missing.len(), list(&missing, 5)));
    }
    if imports > 0 {
        warn(out, "PERF_CSS_IMPORT_CHAIN", url, true, format!("{imports} CSS @import(s) found: each adds a network round-trip before render"));
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Start-page checks: the probed subresources
// ─────────────────────────────────────────────────────────────────────────────

/// Assets of one kind, over a size, from their content-length.
fn over(assets: &[AssetProbe], kinds: &[AssetKind], limit: usize) -> Vec<String> {
    assets
        .iter()
        .filter(|a| kinds.contains(&a.kind) && ok_status(&a.probe))
        .filter(|a| size(&a.probe).is_some_and(|s| s > limit))
        .map(|a| format!("{} ({} KB)", a.probe.url, size(&a.probe).unwrap_or(0) / KB))
        .collect()
}

fn start_assets(inputs: &SiteInputs, page: &CrawledPage, out: &mut Vec<Finding>) {
    let url = Some(page.url.as_str());
    let assets = &inputs.probes.assets;
    let host = host_of_url(&page.url);
    let same_host: Vec<&AssetProbe> = assets.iter().filter(|a| host_of_url(&a.probe.url) == host).collect();

    let css_big = over(assets, &[AssetKind::Stylesheet], 150 * KB);
    if !css_big.is_empty() {
        warn(out, "PERF_CSS_FILE_LARGE", url, true, format!("{} CSS file(s) over 150 KB: {}", css_big.len(), list(&css_big, 5)));
    }
    let js_big = over(assets, &[AssetKind::Script], 250 * KB);
    if !js_big.is_empty() {
        warn(out, "PERF_JS_FILE_LARGE", url, true, format!("{} JavaScript file(s) over 250 KB: {}", js_big.len(), list(&js_big, 5)));
    }
    let mut images = over(assets, &[AssetKind::Image], 100 * KB);
    images.extend(assets.iter().filter(|a| a.kind == AssetKind::Image && {
        let p = without_query(&a.probe.url).to_ascii_lowercase();
        [".bmp", ".tif", ".tiff"].iter().any(|x| p.ends_with(x))
    }).map(|a| a.probe.url.clone()));
    if !images.is_empty() {
        warn(out, "PERF_IMAGE_ENCODING", url, true, format!("{} image(s) over 100 KB or in BMP/TIFF: {}", images.len(), list(&images, 5)));
    }

    let total: usize = page.html.len()
        + assets.iter().filter(|a| ok_status(&a.probe)).filter_map(|a| size(&a.probe)).sum::<usize>();
    if total > 1600 * KB {
        warn(out, "PERF_ASSET_TOTAL_WEIGHT", url, true, format!("Page weight is about {} KB with its subresources (over 1600 KB)", total / KB));
    }

    let short: Vec<String> = same_host
        .iter()
        .filter(|a| ok_status(&a.probe) && short_cache(a.probe.header("cache-control")))
        .map(|a| a.probe.url.clone())
        .collect();
    if !short.is_empty() {
        warn(out, "PERF_ASSET_CACHE_SHORT", url, true, format!("{} same-host asset(s) cached under an hour or not at all: {}", short.len(), list(&short, 5)));
    }
    let uncached: Vec<String> = same_host
        .iter()
        .filter(|a| ok_status(&a.probe) && !has_cache_policy(&a.probe.headers))
        .map(|a| a.probe.url.clone())
        .collect();
    if !uncached.is_empty() {
        warn(out, "PERF_CACHE_HEADERS_MISSING", url, true, format!("{} same-host asset(s) without Cache-Control or Expires: {}", uncached.len(), list(&uncached, 5)));
    }

    let maps: Vec<String> = same_host
        .iter()
        .filter(|a| {
            matches!(a.kind, AssetKind::Script | AssetKind::Stylesheet)
                && (a.probe.body.to_ascii_lowercase().contains("sourcemappingurl=") || a.probe.header("sourcemap").is_some() || a.probe.header("x-sourcemap").is_some())
        })
        .map(|a| a.probe.url.clone())
        .collect();
    if !maps.is_empty() {
        warn(out, "PERF_SOURCE_MAP_EXPOSED", url, true, format!("{} same-host asset(s) expose a source map: {}", maps.len(), list(&maps, 5)));
    }

    let css_min: Vec<String> = same_host
        .iter()
        .filter(|a| a.kind == AssetKind::Stylesheet && a.probe.body.len() >= 2048 && unminified_css(&a.probe.body))
        .map(|a| a.probe.url.clone())
        .collect();
    if !css_min.is_empty() {
        warn(out, "PERF_UNMINIFIED_CSS", url, true, format!("{} same-host stylesheet(s) appear unminified: {}", css_min.len(), list(&css_min, 5)));
    }
    let js_min: Vec<String> = same_host
        .iter()
        .filter(|a| a.kind == AssetKind::Script && a.probe.body.len() >= 2048 && unminified_js(&a.probe.body))
        .map(|a| a.probe.url.clone())
        .collect();
    if !js_min.is_empty() {
        warn(out, "PERF_UNMINIFIED_JS", url, true, format!("{} same-host script(s) appear unminified: {}", js_min.len(), list(&js_min, 5)));
    }

    let bodies: Vec<&str> = assets
        .iter()
        .filter(|a| a.kind == AssetKind::Stylesheet && ok_status(&a.probe))
        .map(|a| a.probe.body.as_str())
        .collect();
    css_checks(&bodies, url, out);

    if let Some(robots) = inputs.robots_txt.as_deref() {
        let rules = Robots::parse_for(robots, "*");
        let blocked: Vec<String> = same_host
            .iter()
            .filter(|a| matches!(a.kind, AssetKind::Script | AssetKind::Stylesheet) && !rules.allows(path_of(&a.probe.url)))
            .map(|a| a.probe.url.clone())
            .collect();
        if !blocked.is_empty() {
            warn(out, "JS_STATIC_BLOCKED_RESOURCE", url, true, format!("robots.txt disallows {} script or stylesheet(s): {}", blocked.len(), list(&blocked, 5)));
        }
    }

    let failed: Vec<String> = assets
        .iter()
        .filter(|a| a.probe.status >= 400)
        .map(|a| format!("{} ({})", a.probe.url, a.probe.status))
        .collect();
    if !failed.is_empty() {
        warn(out, "JS_STATIC_FAILED_SUBRESOURCE", url, true, format!("{} subresource(s) returned an error: {}", failed.len(), list(&failed, 5)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_rules::Probes;

    fn page_with(html: &str) -> SiteInputs {
        SiteInputs {
            start_url: "https://ex.test/".to_string(),
            pages: vec![CrawledPage {
                url: "https://ex.test/".to_string(),
                status: 200,
                html: html.to_string(),
                fetch_ms: 100,
                headers: vec![("Cache-Control".to_string(), "max-age=60".to_string())],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn with_assets(html: &str, assets: Vec<AssetProbe>, robots: Option<&str>) -> SiteInputs {
        let mut inputs = page_with(html);
        inputs.probes = Probes { assets, ..Default::default() };
        inputs.robots_txt = robots.map(str::to_string);
        inputs
    }

    fn asset(kind: AssetKind, url: &str, status: u16, headers: &[(&str, &str)], body: &str) -> AssetProbe {
        AssetProbe {
            kind,
            probe: Probe {
                url: url.to_string(),
                status,
                headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
                body: body.to_string(),
            },
        }
    }

    fn codes_of(inputs: &SiteInputs) -> Vec<(&'static str, bool)> {
        let page = &inputs.pages[0];
        page_checks(inputs, page, true)
            .iter()
            .map(|f| {
                assert_eq!(f.severity, SignalSeverity::Warn, "{} is not a Warn", f.code);
                (f.code, f.penalized)
            })
            .collect()
    }

    fn fires(inputs: &SiteInputs, code: &str) -> bool {
        codes_of(inputs).iter().any(|(c, _)| *c == code)
    }

    #[test]
    fn html_rules_fire_and_stay_quiet() {
        let big_body = |n: usize, item: &str| format!("<body>{}</body>", item.repeat(n));
        let stylesheets = |n: usize| "<head>".to_string() + &"<link rel=\"stylesheet\" href=\"a.css\">".repeat(n) + "</head><body></body>";
        let font = "https://fonts.googleapis.com/css2?family=Inter";
        let cases: Vec<(&str, String, String)> = vec![
            ("PERF_DOM_LARGE", big_body(1600, "<div></div>"), big_body(3, "<div></div>")),
            ("PERF_DOM_DEEP", format!("<body>{}x", "<div>".repeat(40)), "<body><div><div><p>x</p></div></div></body>".to_string()),
            ("PERF_DOM_WIDE", format!("<body><ul>{}</ul></body>", "<li>a</li>".repeat(61)), format!("<body><ul>{}</ul></body>", "<li>a</li>".repeat(60))),
            ("PERF_PAGE_WEIGHT_LARGE", big_body(310 * KB, "x"), big_body(3, "x")),
            ("PERF_RENDER_BLOCKING_HEAD", stylesheets(4), stylesheets(2)),
            ("PERF_BLOCKING_SCRIPT_HEAD", "<head><script src=\"/a.js\"></script></head>".to_string(), "<head><script src=\"/a.js\" async></script></head>".to_string()),
            ("PERF_CSS_IMPORT_CHAIN", "<style>@import url(a.css);</style>".to_string(), "<style>/* @import url(a.css); */ a{}</style>".to_string()),
            ("PERF_FONT_DISPLAY_MISSING", "<style>@font-face{font-family:\"Foo\";src:url(a.woff2)}</style>".to_string(), "<style>@font-face{font-family:Foo;font-display:swap}</style>".to_string()),
            ("PERF_FONT_RENDER_BLOCKING", format!("<head><link rel=\"stylesheet\" href=\"{font}\"></head>"), format!("<head><link rel=\"stylesheet\" media=\"print\" href=\"{font}\"></head>")),
            ("PERF_GOOGLE_FONTS_NO_PRECONNECT", format!("<head><link rel=\"stylesheet\" href=\"{font}\"></head>"), format!("<head><link rel=\"stylesheet\" href=\"{font}\"><link rel=\"preconnect\" href=\"https://fonts.gstatic.com\"></head>")),
            ("PERF_PRECONNECT_MISSING", "<body><script src=\"https://cdn.jsdelivr.net/npm/x.js\"></script></body>".to_string(), "<head><link rel=\"preconnect\" href=\"https://cdn.jsdelivr.net\"></head><body><script src=\"https://cdn.jsdelivr.net/npm/x.js\"></script></body>".to_string()),
            ("PERF_LAZY_ABOVE_FOLD", "<body><img src=\"/a.jpg\" loading=\"lazy\" width=\"800\" height=\"600\"></body>".to_string(), "<body><img src=\"/a.jpg\"></body>".to_string()),
            ("PERF_CAROUSEL_HIDDEN_EAGER", "<body><div class=\"swiper\"><div aria-hidden=\"true\"><img src=\"/s2.jpg\"></div></div></body>".to_string(), "<body><div class=\"swiper\"><div aria-hidden=\"true\"><img src=\"/s2.jpg\" loading=\"lazy\"></div></div></body>".to_string()),
            ("PERF_LCP_NOT_PRELOADED", "<body><img src=\"/hero.jpg\" width=\"1200\" height=\"600\"></body>".to_string(), "<head><link rel=\"preload\" as=\"image\" href=\"/hero.jpg?v=2\"></head><body><img src=\"/hero.jpg\" width=\"1200\" height=\"600\"></body>".to_string()),
            ("PERF_LCP_NOT_PRIORITIZED", "<body><img src=\"/hero.jpg\" width=\"1200\" height=\"600\"></body>".to_string(), "<body><img src=\"/hero.jpg\" width=\"1200\" height=\"600\" fetchpriority=\"high\"></body>".to_string()),
            ("PERF_LEGACY_POLYFILL", "<body><script src=\"https://cdn.example.com/core-js@3/index.js\"></script></body>".to_string(), "<body><script src=\"/app.js\"></script></body>".to_string()),
            ("PERF_LEGACY_ES5_CODE", format!("<script>{}</script>", "function _classCallCheck(a){}\n".repeat(20)), format!("<script>{}</script>", "const a = 1;\n".repeat(60))),
            ("PERF_DUPLICATE_JS", "<script src=\"https://unpkg.com/jquery@3.6.0/dist/jquery.js\"></script><script src=\"https://unpkg.com/jquery@3.7.1/dist/jquery.js\"></script>".to_string(), "<script src=\"https://unpkg.com/jquery@3.6.0/dist/jquery.js\"></script>".to_string()),
            ("PERF_GIF_ANIMATION", "<body><img src=\"/a.gif\"></body>".to_string(), "<body><img src=\"/a.png\"></body>".to_string()),
            ("PERF_INLINE_JS_LARGE", format!("<script>{}</script>", "a();".repeat(50_000)), "<script>a();</script>".to_string()),
            ("PERF_INP_BLOCKING_SCRIPTS", format!("<body>{}</body>", "<script src=\"/a.js\"></script>".repeat(4)), format!("<body>{}</body>", "<script src=\"/a.js\"></script>".repeat(3))),
            ("PERF_INP_THIRD_PARTY_SCRIPTS", format!("<body>{}</body>", "<script src=\"https://www.googletagmanager.com/gtm.js\" async></script>".repeat(6)), format!("<body>{}</body>", "<script src=\"https://www.googletagmanager.com/gtm.js\" async></script>".repeat(5))),
            ("PERF_IFRAME_NO_DIMENSIONS", "<body><iframe src=\"https://maps.example.com/x\"></iframe></body>".to_string(), "<body><iframe src=\"https://maps.example.com/x\" width=\"600\" height=\"400\"></iframe></body>".to_string()),
            ("PERF_IMAGE_NO_DIMENSIONS", "<body><img src=\"/a.png\"></body>".to_string(), "<body><img src=\"/a.png\" width=\"10\" height=\"10\"></body>".to_string()),
            ("PERF_UNMINIFIED_CSS", format!("<style>{}</style>", ".a {\n  color: red;\n}\n".repeat(120)), format!("<style>{}</style>", ".a{color:red}".repeat(200))),
            ("PERF_UNMINIFIED_JS", format!("<script>{}</script>", "var a = 1;\n".repeat(300)), format!("<script>{}</script>", "var a=1;".repeat(300))),
            ("PERF_SOURCE_MAP_EXPOSED", "<script>x();\n//# sourceMappingURL=app.js.map</script>".to_string(), "<script>x();</script>".to_string()),
            ("PERF_FRAMEWORK_PAYLOAD", format!("<body><p>{}</p><script id=\"__NEXT_DATA__\" type=\"application/json\">{}</script></body>", "word ".repeat(400), "x".repeat(110_000)), "<body><p>word</p><script id=\"__NEXT_DATA__\" type=\"application/json\">{}</script></body>".to_string()),
            ("JS_STATIC_DOCUMENT_WRITE", "<script>document.write(\"<b>x</b>\")</script>".to_string(), "<script>console.log(1)</script>".to_string()),
            ("JS_STATIC_HASHBANG_URL", "<body><a href=\"#!/about\">About</a></body>".to_string(), "<body><a href=\"/about\">About</a></body>".to_string()),
        ];
        for (code, bad, good) in &cases {
            assert!(fires(&page_with(bad), code), "{code} should fire");
            assert!(!fires(&page_with(good), code), "{code} should not fire");
        }
    }

    #[test]
    fn timing_findings_split_by_threshold() {
        let at = |ms: u64| {
            let mut i = page_with("<body>x</body>");
            i.pages[0].fetch_ms = ms;
            codes_of(&i)
        };
        assert!(at(500).iter().all(|(c, _)| !c.contains("TTFB") && !c.contains("RESPONSE")));
        assert_eq!(at(900).iter().filter(|(c, _)| *c == "PERF_TTFB_ESTIMATE").count(), 1);
        assert!(at(900).contains(&("PERF_TTFB_ESTIMATE", false)));
        assert!(at(1200).contains(&("PERF_RESPONSE_TIME_SLOW", true)));
    }

    #[test]
    fn page_cache_headers_are_checked() {
        let mut bare = page_with("<body>x</body>");
        bare.pages[0].headers.clear();
        assert!(fires(&bare, "PERF_CACHE_HEADERS_MISSING"));
        assert!(!fires(&page_with("<body>x</body>"), "PERF_CACHE_HEADERS_MISSING"));
    }

    #[test]
    fn shell_is_an_estimate_from_word_count() {
        let mut thin = page_with("<body><div id=\"root\"></div><script src=\"/app.js\"></script></body>");
        assert!(codes_of(&thin).contains(&("JS_STATIC_CLIENT_RENDERED_SHELL", false)));
        thin.pages[0].analysis.word_count = 400;
        assert!(!fires(&thin, "JS_STATIC_CLIENT_RENDERED_SHELL"));
    }

    #[test]
    fn start_page_asset_rules() {
        let big = |kind, url: &str, len: &str| asset(kind, url, 200, &[("content-length", len)], "");
        let html = "<body>x</body>";
        let cases: Vec<(&str, SiteInputs, SiteInputs)> = vec![
            (
                "PERF_CSS_FILE_LARGE",
                with_assets(html, vec![big(AssetKind::Stylesheet, "https://ex.test/a.css", "200000")], None),
                with_assets(html, vec![big(AssetKind::Stylesheet, "https://ex.test/a.css", "1000")], None),
            ),
            (
                "PERF_JS_FILE_LARGE",
                with_assets(html, vec![big(AssetKind::Script, "https://ex.test/a.js", "300000")], None),
                with_assets(html, vec![big(AssetKind::Script, "https://ex.test/a.js", "1000")], None),
            ),
            (
                "PERF_IMAGE_ENCODING",
                with_assets(html, vec![big(AssetKind::Image, "https://ex.test/a.png", "150000")], None),
                with_assets(html, vec![big(AssetKind::Image, "https://ex.test/a.png", "1000")], None),
            ),
            (
                "PERF_ASSET_TOTAL_WEIGHT",
                with_assets(html, vec![big(AssetKind::Script, "https://ex.test/a.js", "1700000")], None),
                with_assets(html, vec![big(AssetKind::Script, "https://ex.test/a.js", "500000")], None),
            ),
            (
                "PERF_ASSET_CACHE_SHORT",
                with_assets(html, vec![asset(AssetKind::Script, "https://ex.test/a.js", 200, &[("cache-control", "max-age=60")], "")], None),
                with_assets(html, vec![asset(AssetKind::Script, "https://ex.test/a.js", 200, &[("cache-control", "max-age=31536000")], "")], None),
            ),
            (
                "PERF_CACHE_HEADERS_MISSING",
                with_assets(html, vec![asset(AssetKind::Script, "https://ex.test/a.js", 200, &[], "")], None),
                with_assets(html, vec![asset(AssetKind::Script, "https://ex.test/a.js", 200, &[("expires", "x")], "")], None),
            ),
            (
                "JS_STATIC_FAILED_SUBRESOURCE",
                with_assets(html, vec![asset(AssetKind::Script, "https://ex.test/a.js", 404, &[], "")], None),
                with_assets(html, vec![asset(AssetKind::Script, "https://ex.test/a.js", 200, &[], "")], None),
            ),
            (
                "JS_STATIC_BLOCKED_RESOURCE",
                with_assets(html, vec![asset(AssetKind::Script, "https://ex.test/static/a.js", 200, &[], "")], Some("User-agent: *\nDisallow: /static/")),
                with_assets(html, vec![asset(AssetKind::Script, "https://ex.test/assets/a.js", 200, &[], "")], Some("User-agent: *\nDisallow: /static/")),
            ),
            (
                "PERF_SOURCE_MAP_EXPOSED",
                with_assets(html, vec![asset(AssetKind::Script, "https://ex.test/a.js", 200, &[], "x();\n//# sourceMappingURL=a.js.map")], None),
                with_assets(html, vec![asset(AssetKind::Script, "https://ex.test/a.js", 200, &[], "x();")], None),
            ),
            (
                "PERF_UNMINIFIED_CSS",
                with_assets(html, vec![asset(AssetKind::Stylesheet, "https://ex.test/a.css", 200, &[], &".a {\n color: red;\n}\n".repeat(200))], None),
                with_assets(html, vec![asset(AssetKind::Stylesheet, "https://ex.test/a.css", 200, &[], &".a{color:red}".repeat(200))], None),
            ),
            (
                "PERF_FONT_DISPLAY_MISSING",
                with_assets(html, vec![asset(AssetKind::Stylesheet, "https://ex.test/a.css", 200, &[], "@font-face{font-family:A;src:url(a.woff2)}")], None),
                with_assets(html, vec![asset(AssetKind::Stylesheet, "https://ex.test/a.css", 200, &[], "@font-face{font-family:A;font-display:swap}")], None),
            ),
            (
                "PERF_CSS_IMPORT_CHAIN",
                with_assets(html, vec![asset(AssetKind::Stylesheet, "https://ex.test/a.css", 200, &[], "@import url(b.css);")], None),
                with_assets(html, vec![asset(AssetKind::Stylesheet, "https://ex.test/a.css", 200, &[], "a{}")], None),
            ),
        ];
        for (code, bad, good) in &cases {
            assert!(fires(bad, code), "{code} should fire");
            assert!(!fires(good, code), "{code} should not fire");
        }
    }

    #[test]
    fn lib_names_and_versions() {
        assert_eq!(lib_name("https://unpkg.com/jquery@3.6.0/dist/jquery.js"), ("jquery".into(), "3.6.0".into()));
        assert_eq!(lib_name("https://cdnjs.cloudflare.com/ajax/libs/jquery/3.6.0/jquery.min.js"), ("jquery".into(), "3.6.0".into()));
        assert_eq!(lib_name("https://ex.test/js/chart-4.2.1.min.js"), ("chart".into(), "4.2.1".into()));
        assert_eq!(lib_name("https://ex.test/static/app.js?v=3"), ("app".into(), String::new()));
    }

    #[test]
    fn minify_signals() {
        assert!(unminified_css(&".a {\n color: red;\n}\n".repeat(120)));
        assert!(!unminified_css(&".a{color:red}".repeat(200)));
        assert!(unminified_js(&"var a = 1;\n".repeat(300)));
        assert!(!unminified_js(&"var a=1;".repeat(300)));
    }

    #[test]
    fn font_blocks_read_family_and_display() {
        let faces = font_faces("@font-face{font-family:'inter';font-display:swap}@font-face{font-family:serif;src:x}");
        assert_eq!(faces, vec![("inter".to_string(), true), ("serif".to_string(), false)]);
    }

    #[test]
    fn coverage_codes_are_listed_and_named() {
        let mut seen = BTreeSet::new();
        for (incumbent, code) in COVERAGE {
            assert!(incumbent.starts_with("seomator:") || incumbent.starts_with("squirrelscan:"));
            assert!(seen.insert(*code), "{code} appears twice in COVERAGE");
            assert!(CODES.contains(code), "{code} is not in CODES");
        }
        for code in CODES {
            assert!(code.starts_with("PERF_") || code.starts_with("JS_STATIC_"), "{code} has the wrong prefix");
        }
        assert_eq!(seen.len(), CODES.len());
    }
}
