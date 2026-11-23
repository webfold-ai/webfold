//! Links, images, mobile, URL and i18n rules. Owned by one author at a time; see `seo_rules/mod.rs`.
//!
//! Every rule reads what the crawl already holds: each page's raw HTML and headers, the probes the
//! audit made for the start page, and the links between crawled pages. Nothing is fetched here.
//! Only Warn and Fail findings are emitted. Rules that need a rendered page, computed styles,
//! requests to other URLs or a second crawl are not implemented; `COVERAGE` lists what is.

mod i18n;
mod images;
mod mobile;
mod scan;
mod urls;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use super::finding;
use crate::crawl_plan::{host_of, normalize, resolve};
use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use scan::El;

/// Pairs of (incumbent rule id, our finding code) this family covers.
pub const COVERAGE: &[(&str, &str)] = &[
    // SEOmator links-*
    ("seomator:links-internal-present", "LINK_DEAD_END"),
    (
        "seomator:links-nofollow-appropriate",
        "LINK_NOFOLLOW_INTERNAL",
    ),
    ("seomator:links-anchor-text", "LINK_ANCHOR_EMPTY"),
    ("seomator:links-anchor-text", "LINK_ANCHOR_GENERIC"),
    ("seomator:links-depth", "LINK_CLICK_DEPTH"),
    ("seomator:links-dead-end-pages", "LINK_DEAD_END"),
    ("seomator:links-https-downgrade", "LINK_HTTPS_DOWNGRADE"),
    ("seomator:links-external-count", "LINK_EXTERNAL_COUNT"),
    ("seomator:links-invalid", "LINK_INVALID_HREF"),
    ("seomator:links-tel-mailto", "LINK_TEL_MAILTO_FORMAT"),
    ("seomator:links-orphan-pages", "LINK_ORPHAN_PAGE"),
    ("seomator:links-localhost", "LINK_LOCALHOST_HREF"),
    ("seomator:links-local-file", "LINK_FILE_PROTOCOL_HREF"),
    ("seomator:links-broken-fragment", "LINK_BROKEN_FRAGMENT"),
    ("seomator:links-excessive", "LINK_EXCESSIVE_LINKS"),
    ("seomator:links-onclick", "LINK_ONCLICK_NAV"),
    ("seomator:links-whitespace-href", "LINK_WHITESPACE_HREF"),
    ("seomator:links-non-http-protocol", "LINK_NON_HTTP_PROTOCOL"),
    (
        "seomator:links-inbound-all-nofollow",
        "LINK_INBOUND_ALL_NOFOLLOW",
    ),
    (
        "seomator:links-inbound-mixed-follow",
        "LINK_INBOUND_MIXED_FOLLOW",
    ),
    (
        "seomator:links-inbound-low-quality",
        "LINK_INBOUND_ALL_NOFOLLOW",
    ),
    (
        "seomator:links-inbound-anchor-text",
        "LINK_INBOUND_GENERIC_ANCHORS",
    ),
    ("seomator:links-nofollow-internal", "LINK_NOFOLLOW_INTERNAL"),
    ("seomator:links-weak-inbound", "LINK_WEAK_INBOUND"),
    ("seomator:links-chrome-inbound", "LINK_CHROME_ONLY_INBOUND"),
    // SEOmator images-*
    ("seomator:images-alt-present", "IMG_ALT_MISSING"),
    ("seomator:images-alt-quality", "IMG_ALT_QUALITY"),
    ("seomator:images-dimensions", "IMG_DIMENSIONS_MISSING"),
    ("seomator:images-lazy-loading", "IMG_LAZY_MISSING"),
    ("seomator:images-modern-format", "IMG_LEGACY_FORMAT"),
    ("seomator:images-size", "IMG_FILE_SIZE_LARGE"),
    ("seomator:images-responsive", "IMG_NOT_RESPONSIVE"),
    ("seomator:images-broken", "IMG_BROKEN"),
    ("seomator:images-figure-captions", "IMG_FIGURE_NO_CAPTION"),
    ("seomator:images-filename-quality", "IMG_FILENAME_QUALITY"),
    ("seomator:images-inline-svg-size", "IMG_INLINE_SVG_LARGE"),
    ("seomator:images-picture-element", "IMG_PICTURE_NO_FALLBACK"),
    ("seomator:images-alt-length", "IMG_ALT_TOO_LONG"),
    // SEOmator mobile-*
    (
        "seomator:mobile-viewport-width",
        "MOBILE_VIEWPORT_FIXED_WIDTH",
    ),
    (
        "seomator:mobile-multiple-viewports",
        "MOBILE_VIEWPORT_MULTIPLE",
    ),
    ("seomator:mobile-image-maps", "MOBILE_IMAGE_MAP"),
    (
        "seomator:mobile-viewport-content",
        "MOBILE_VIEWPORT_CONTENT",
    ),
    // SEOmator url-*
    ("seomator:url-slug-keywords", "URL_SLUG_NUMERIC_ID"),
    ("seomator:url-stop-words", "URL_STOP_WORDS"),
    ("seomator:url-uppercase", "URL_UPPERCASE"),
    ("seomator:url-underscores", "URL_UNDERSCORES"),
    ("seomator:url-double-slash", "URL_DOUBLE_SLASH"),
    ("seomator:url-spaces", "URL_SPACES"),
    ("seomator:url-non-ascii", "URL_NON_ASCII"),
    ("seomator:url-length", "URL_LENGTH"),
    ("seomator:url-repetitive-path", "URL_REPETITIVE_PATH"),
    ("seomator:url-parameters", "URL_PARAMETERS_EXCESSIVE"),
    ("seomator:url-session-ids", "URL_SESSION_ID"),
    ("seomator:url-tracking-params", "URL_TRACKING_PARAM"),
    ("seomator:url-internal-search", "URL_INTERNAL_SEARCH"),
    ("seomator:url-http-https-duplicate", "URL_HTTP_DUPLICATE"),
    // SEOmator i18n-*
    ("seomator:i18n-lang-attribute", "I18N_LANG_FORMAT"),
    ("seomator:i18n-hreflang", "I18N_HREFLANG_MISSING"),
    (
        "seomator:i18n-hreflang-return-links",
        "I18N_HREFLANG_NO_RETURN",
    ),
    (
        "seomator:i18n-hreflang-to-noindex",
        "I18N_HREFLANG_TO_NOINDEX",
    ),
    (
        "seomator:i18n-hreflang-to-non-canonical",
        "I18N_HREFLANG_TO_NON_CANONICAL",
    ),
    (
        "seomator:i18n-hreflang-to-broken",
        "I18N_HREFLANG_TO_BROKEN",
    ),
    (
        "seomator:i18n-hreflang-lang-mismatch",
        "I18N_HREFLANG_LANG_MISMATCH",
    ),
    (
        "seomator:i18n-hreflang-multiple-methods",
        "I18N_HREFLANG_MULTIPLE_METHODS",
    ),
    (
        "seomator:i18n-hreflang-incoming-invalid",
        "I18N_HREFLANG_INCOMING_INVALID",
    ),
    // squirrelscan links/*
    ("squirrelscan:links/internal-links", "LINK_DEAD_END"),
    ("squirrelscan:links/internal-links", "LINK_EXCESSIVE_LINKS"),
    ("squirrelscan:links/invalid-links", "LINK_INVALID_HREF"),
    (
        "squirrelscan:links/nofollow-internal",
        "LINK_NOFOLLOW_INTERNAL",
    ),
    ("squirrelscan:links/orphan-pages", "LINK_ORPHAN_PAGE"),
    ("squirrelscan:links/orphan-pages", "LINK_WEAK_INBOUND"),
    (
        "squirrelscan:links/weak-internal-links",
        "LINK_WEAK_INBOUND",
    ),
    ("squirrelscan:links/click-depth", "LINK_CLICK_DEPTH"),
    (
        "squirrelscan:links/no-contextual-inbound",
        "LINK_CHROME_ONLY_INBOUND",
    ),
    ("squirrelscan:links/dead-end-pages", "LINK_DEAD_END"),
    ("squirrelscan:links/anchor-text", "LINK_ANCHOR_EMPTY"),
    ("squirrelscan:links/anchor-text", "LINK_ANCHOR_GENERIC"),
    ("squirrelscan:links/anchor-mismatch", "LINK_ANCHOR_MISMATCH"),
    (
        "squirrelscan:links/anchor-target-conflict",
        "LINK_ANCHOR_TARGET_CONFLICT",
    ),
    (
        "squirrelscan:links/generic-anchor-density",
        "LINK_GENERIC_ANCHOR_DENSITY",
    ),
    ("squirrelscan:links/https-downgrade", "LINK_HTTPS_DOWNGRADE"),
    (
        "squirrelscan:links/nav-set-divergence",
        "LINK_NAV_DIVERGENT",
    ),
    ("squirrelscan:links/tel-mailto", "LINK_TEL_MAILTO_FORMAT"),
    // squirrelscan images/*
    ("squirrelscan:images/alt-text", "IMG_ALT_MISSING"),
    ("squirrelscan:images/dimensions", "IMG_DIMENSIONS_MISSING"),
    ("squirrelscan:images/aspect-mismatch", "IMG_ASPECT_MISMATCH"),
    ("squirrelscan:images/modern-format", "IMG_LEGACY_FORMAT"),
    ("squirrelscan:images/srcset", "IMG_NOT_RESPONSIVE"),
    ("squirrelscan:images/lazy-loading", "IMG_LAZY_MISSING"),
    (
        "squirrelscan:images/filename-quality",
        "IMG_FILENAME_QUALITY",
    ),
    ("squirrelscan:images/svg-inline", "IMG_INLINE_SVG_LARGE"),
    ("squirrelscan:images/broken-images", "IMG_BROKEN"),
    (
        "squirrelscan:images/figure-figcaption",
        "IMG_FIGURE_NO_CAPTION",
    ),
    (
        "squirrelscan:images/picture-element",
        "IMG_PICTURE_NO_FALLBACK",
    ),
    ("squirrelscan:images/image-file-size", "IMG_FILE_SIZE_LARGE"),
    ("squirrelscan:images/offscreen-lazy", "IMG_LAZY_MISSING"),
    ("squirrelscan:images/optimized", "IMG_LEGACY_FORMAT"),
    ("squirrelscan:images/hotlinked", "IMG_HOTLINKED"),
    // squirrelscan mobile/*
    ("squirrelscan:mobile/viewport", "MOBILE_VIEWPORT_MISSING"),
    (
        "squirrelscan:mobile/viewport",
        "MOBILE_VIEWPORT_FIXED_WIDTH",
    ),
    ("squirrelscan:mobile/viewport", "MOBILE_VIEWPORT_CONTENT"),
    (
        "squirrelscan:mobile/viewport-zoom",
        "MOBILE_VIEWPORT_ZOOM_DISABLED",
    ),
    ("squirrelscan:mobile/tap-targets", "MOBILE_TAP_TARGET_SMALL"),
    ("squirrelscan:mobile/font-size", "MOBILE_FONT_SIZE_SMALL"),
    ("squirrelscan:mobile/input-zoom", "MOBILE_INPUT_ZOOM"),
    (
        "squirrelscan:mobile/horizontal-scroll",
        "MOBILE_HORIZONTAL_SCROLL",
    ),
    ("squirrelscan:mobile/interstitials", "MOBILE_INTERSTITIAL"),
    // squirrelscan url/*
    ("squirrelscan:url/length", "URL_LENGTH_LONG"),
    ("squirrelscan:url/slug-keywords", "URL_SLUG_NUMERIC_ID"),
    ("squirrelscan:url/hyphens", "URL_UNDERSCORES"),
    ("squirrelscan:url/lowercase", "URL_UPPERCASE"),
    ("squirrelscan:url/trailing-slash", "URL_TRAILING_SLASH"),
    (
        "squirrelscan:url/trailing-slash",
        "URL_TRAILING_SLASH_DUPLICATE",
    ),
    ("squirrelscan:url/parameters", "URL_PARAMETERS_EXCESSIVE"),
    ("squirrelscan:url/session-ids", "URL_SESSION_ID"),
    ("squirrelscan:url/special-chars", "URL_SPECIAL_CHARS"),
    ("squirrelscan:url/stop-words", "URL_STOP_WORDS"),
    ("squirrelscan:url/slug-convention", "URL_SLUG_CONVENTION"),
    // squirrelscan i18n/*
    ("squirrelscan:i18n/lang-attribute", "I18N_LANG_FORMAT"),
    (
        "squirrelscan:i18n/hreflang-targets",
        "I18N_HREFLANG_NO_RETURN",
    ),
    (
        "squirrelscan:i18n/hreflang-targets",
        "I18N_HREFLANG_TO_NOINDEX",
    ),
    (
        "squirrelscan:i18n/hreflang-targets",
        "I18N_HREFLANG_TO_BROKEN",
    ),
    ("squirrelscan:i18n/locale-mixing", "I18N_LOCALE_MIXING"),
    // squirrelscan reliability/*
    (
        "squirrelscan:reliability/broken-resources",
        "LINK_BROKEN_RESOURCE",
    ),
    ("squirrelscan:reliability/broken-resources", "IMG_BROKEN"),
];

/// Anchor texts that carry no destination on their own. Shared by the anchor rules.
const GENERIC_ANCHORS: [&str; 6] = [
    "click here",
    "here",
    "read more",
    "learn more",
    "more",
    "link",
];
/// Conventional labels that point to the same kind of page everywhere. Ignored by the conflict rule.
const CONVENTIONAL_ANCHORS: [&str; 6] = [
    "view all", "next", "previous", "log in", "sign in", "privacy",
];
/// Words that say nothing about a page's topic. Ignored when comparing anchors with titles.
const STOP_WORDS: [&str; 22] = [
    "the", "and", "for", "with", "from", "your", "our", "a", "an", "of", "to", "in", "on", "at",
    "by", "is", "are", "how", "what", "who", "all", "more",
];

/// A finding with the warning severity used by every rule in this family.
pub(super) fn flag(
    category: &'static str,
    code: &'static str,
    message: String,
    url: Option<&str>,
    penalized: bool,
) -> Finding {
    finding(
        category,
        code,
        SignalSeverity::Warn,
        message,
        url,
        penalized,
    )
}

/// Run every family rule over the audit inputs. A page that did not return 2xx judges nothing.
pub fn page_checks(inputs: &SiteInputs, page: &CrawledPage, is_start: bool) -> Vec<Finding> {
    if !super::is_ok(page) {
        return Vec::new();
    }
    let p = Parsed::new(page);
    let mut out = Vec::new();
    page_link_rules(&p, &mut out);
    if is_start {
        broken_resources(inputs, &page.url, &mut out);
    }
    images::page_checks(inputs, &p, is_start, &mut out);
    mobile::page_checks(&p, &mut out);
    urls::page_checks(&p, &mut out);
    i18n::page_checks(&p, &mut out);
    out
}

/// Rules that judge the crawl as a whole, or a page against the rest of the crawl.
pub fn site_checks(inputs: &SiteInputs) -> Vec<Finding> {
    let site = Site::new(inputs);
    let mut out = Vec::new();
    site_link_rules(&site, &mut out);
    anchor_rules(&site, &mut out);
    urls::site_checks(&site, &mut out);
    i18n::site_checks(&site, &mut out);
    out
}

// ─────────────────────────────────────────────────────────────────────────────
// Shared reading of pages
// ─────────────────────────────────────────────────────────────────────────────

/// One page with its elements read once.
pub(super) struct Parsed<'a> {
    pub page: &'a CrawledPage,
    pub els: Vec<El>,
    /// Every `id` attribute, and every `a name`, on the page.
    pub ids: HashSet<String>,
}

impl<'a> Parsed<'a> {
    fn new(page: &'a CrawledPage) -> Self {
        let els = scan::elements(&page.html);
        let mut ids = HashSet::new();
        for e in &els {
            if let Some(id) = e.attr("id") {
                ids.insert(id.to_string());
            }
            if e.name == "a" {
                if let Some(name) = e.attr("name") {
                    ids.insert(name.to_string());
                }
            }
        }
        Self { page, els, ids }
    }

    pub(super) fn html(&self) -> &'a str {
        let page: &'a CrawledPage = self.page;
        &page.html
    }

    pub(super) fn named(&self, name: &str) -> Vec<&El> {
        self.els.iter().filter(|e| e.name == name).collect()
    }

    /// Normalised identity of the page.
    pub(super) fn key(&self) -> Option<String> {
        normalize(&self.page.url)
    }
}

/// The crawl, read once. Only pages that returned 2xx are parsed and indexed.
pub(super) struct Site<'a> {
    pub inputs: &'a SiteInputs,
    pub pages: Vec<Parsed<'a>>,
    pub index: HashMap<String, usize>,
}

impl<'a> Site<'a> {
    fn new(inputs: &'a SiteInputs) -> Self {
        let pages: Vec<Parsed<'a>> = inputs
            .pages
            .iter()
            .filter(|p| super::is_ok(p))
            .map(Parsed::new)
            .collect();
        let index = pages
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.key().map(|k| (k, i)))
            .collect();
        Self {
            inputs,
            pages,
            index,
        }
    }

    pub(super) fn start_key(&self) -> Option<String> {
        normalize(&self.inputs.start_url)
    }

    pub(super) fn by_key(&self, key: &str) -> Option<&Parsed<'a>> {
        self.index.get(key).and_then(|&i| self.pages.get(i))
    }
}

/// One internal link of a page, resolved against the page URL.
pub(super) struct Edge {
    /// Normalised key of the target page. A same-page fragment points at the page itself.
    pub to: String,
    /// The fragment after `#`, when it is not empty.
    pub fragment: Option<String>,
    pub nofollow: bool,
    /// Inside a `nav`, `header`, `footer` or `aside` landmark.
    pub chrome: bool,
    /// Visible text of the link, whitespace collapsed.
    pub text: String,
}

/// Split an href into the absolute URL without its fragment, and the fragment. `None` for hrefs
/// that do not name a page (javascript:, mailto:, tel:, data:, unparseable).
pub(super) fn split_href(base: &str, href: &str) -> Option<(String, Option<String>)> {
    let raw = href.trim();
    if let Some(frag) = raw.strip_prefix('#') {
        let page = base.split('#').next().unwrap_or(base);
        return Some((page.to_string(), Some(frag.to_string())));
    }
    let abs = resolve(base, raw)?;
    match abs.split_once('#') {
        Some((url, frag)) => Some((url.to_string(), Some(frag.to_string()))),
        None => Some((abs, None)),
    }
}

/// The internal links of a page, including same-page fragments and self-links.
pub(super) fn internal_edges(p: &Parsed) -> Vec<Edge> {
    let html = p.html();
    let base = p.page.url.as_str();
    let host = host_of(base);
    let mut out = Vec::new();
    for a in p.named("a") {
        let Some(href) = a.attr("href") else { continue };
        let Some((abs, fragment)) = split_href(base, href) else {
            continue;
        };
        if host_of(&abs) != host {
            continue;
        }
        let Some(to) = normalize(&abs) else { continue };
        out.push(Edge {
            to,
            fragment: fragment.filter(|f| !f.is_empty()),
            nofollow: rel_has(a, "nofollow"),
            chrome: a.chrome,
            text: scan::text_of(a.inner(html)),
        });
    }
    out
}

/// Absolute URLs of a page's internal anchors, fragments removed, query strings as written.
pub(super) fn internal_urls(p: &Parsed) -> Vec<String> {
    let base = p.page.url.as_str();
    let host = host_of(base);
    p.named("a")
        .into_iter()
        .filter_map(|a| a.attr("href"))
        .filter_map(|h| split_href(base, h))
        .map(|(u, _)| u)
        .filter(|u| host_of(u) == host)
        .collect()
}

/// Whether a link's `rel` lists the given token.
pub(super) fn rel_has(a: &El, token: &str) -> bool {
    a.attr("rel").is_some_and(|r| {
        r.split_ascii_whitespace()
            .any(|t| t.eq_ignore_ascii_case(token))
    })
}

/// Whether two URLs share a registrable domain: `www.example.com` and `cdn.example.com` do.
pub(super) fn same_site(url: &str, base: &str) -> bool {
    fn root(url: &str) -> String {
        let host = host_of(url);
        let name = host.split(':').next().unwrap_or("");
        let labels: Vec<&str> = name.rsplit('.').take(2).collect();
        labels.into_iter().rev().collect::<Vec<_>>().join(".")
    }
    let (a, b) = (root(url), root(base));
    !a.is_empty() && a == b
}

/// The path of a URL, without query or fragment. `/` when there is none.
pub(super) fn path_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let Some(slash) = rest.find('/') else {
        return "/";
    };
    let path = &rest[slash..];
    path.split(|c| c == '?' || c == '#').next().unwrap_or("/")
}

/// Whether a page is kept out of the index by a robots meta tag or an `X-Robots-Tag` header.
pub(super) fn noindex(page: &CrawledPage) -> bool {
    let meta = page.analysis.robots.as_deref().unwrap_or("");
    let header = super::header_of(&page.headers, "x-robots-tag").unwrap_or("");
    meta.split(',')
        .chain(header.split(','))
        .map(|d| {
            d.rsplit(':')
                .next()
                .unwrap_or(d)
                .trim()
                .to_ascii_lowercase()
        })
        .any(|d| d == "noindex" || d == "none")
}

/// Whether anchor text is one of the generic phrases that say nothing about the destination.
pub(super) fn is_generic(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    GENERIC_ANCHORS.contains(&lower.as_str())
}

/// The first few items of a list, for a finding's message.
pub(super) fn examples(items: &[String]) -> String {
    let shown: Vec<&str> = items.iter().take(3).map(String::as_str).collect();
    let more = items.len().saturating_sub(shown.len());
    if more == 0 {
        shown.join(", ")
    } else {
        format!("{} and {more} more", shown.join(", "))
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Per-page link rules
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Default)]
struct Hits {
    empty: Vec<String>,
    generic: Vec<String>,
    nofollow: Vec<String>,
    downgrade: Vec<String>,
    invalid: Vec<String>,
    whitespace: Vec<String>,
    non_http: Vec<String>,
    localhost: Vec<String>,
    local_file: Vec<String>,
    tel_mail: Vec<String>,
    onclick: Vec<String>,
}

fn report(
    out: &mut Vec<Finding>,
    code: &'static str,
    penalized: bool,
    url: &str,
    what: &str,
    items: &[String],
) {
    if !items.is_empty() {
        let message = format!("{} {what}: {}", items.len(), examples(items));
        out.push(flag("links", code, message, Some(url), penalized));
    }
}

fn page_link_rules(p: &Parsed, out: &mut Vec<Finding>) {
    let url = p.page.url.as_str();
    let html = p.html();
    let https = url.starts_with("https://");
    let own = p.key();
    let mut hits = Hits::default();
    let mut external: HashSet<String> = HashSet::new();
    let mut internal_anchors = 0usize;

    for a in p.named("a") {
        let raw = a.attr("href");
        let trimmed = raw.map_or("", str::trim);
        let lower = trimmed.to_ascii_lowercase();
        let text = scan::text_of(a.inner(html));
        let js_nav = lower.starts_with("javascript:") || trimmed == "#";
        if a.has("onclick") && (raw.is_none() || js_nav) {
            hits.onclick.push(if trimmed.is_empty() {
                "(no href)".to_string()
            } else {
                trimmed.to_string()
            });
        }
        let Some(raw) = raw else { continue };
        if trimmed.is_empty() {
            hits.invalid.push("(empty href)".to_string());
            continue;
        }
        if trimmed.starts_with('#') {
            continue;
        }
        if raw != trimmed {
            hits.whitespace.push(trimmed.to_string());
        }
        if scan::anchor_name(a, html).is_empty() {
            hits.empty.push(trimmed.to_string());
        }
        if is_generic(&text) {
            hits.generic.push(text);
        }
        if lower.starts_with("javascript:") {
            hits.invalid.push(trimmed.to_string());
            continue;
        }
        if is_windows_path(trimmed) {
            hits.local_file.push(trimmed.to_string());
            continue;
        }
        if let Some(scheme) = scheme_of(&lower) {
            match scheme {
                "http" | "https" => {}
                "mailto" | "tel" => {
                    if tel_mailto_invalid(&lower) {
                        hits.tel_mail.push(trimmed.to_string());
                    }
                    continue;
                }
                "file" => {
                    hits.local_file.push(trimmed.to_string());
                    continue;
                }
                _ => {
                    hits.non_http.push(trimmed.to_string());
                    continue;
                }
            }
        }
        if trimmed
            .chars()
            .any(|c| matches!(c, '<' | '>' | '"' | '|' | '\\'))
        {
            hits.invalid.push(trimmed.to_string());
            continue;
        }
        let host = host_of(trimmed);
        if trimmed.contains("://") && host.is_empty() {
            hits.invalid.push(trimmed.to_string());
            continue;
        }
        let bare = host.split(':').next().unwrap_or("");
        if matches!(bare, "localhost" | "127.0.0.1" | "0.0.0.0") || host.starts_with("[::1]") {
            hits.localhost.push(trimmed.to_string());
        }
        if https && lower.starts_with("http://") {
            hits.downgrade.push(trimmed.to_string());
        }
        let Some((abs, _)) = split_href(url, trimmed) else {
            continue;
        };
        if host_of(&abs) == host_of(url) {
            internal_anchors += 1;
            if rel_has(a, "nofollow") && !abs.contains("/cdn-cgi/l/email-protection") {
                hits.nofollow.push(trimmed.to_string());
            }
        } else {
            external.insert(abs);
        }
    }

    // Navigation wired to any element's onclick, not only to anchors.
    for el in p.els.iter().filter(|e| e.name != "a") {
        let js = el.attr("onclick").unwrap_or("").to_ascii_lowercase();
        if js.contains("location") || js.contains("window.open") {
            hits.onclick.push(format!("<{}>", el.name));
        }
    }

    report(
        out,
        "LINK_ANCHOR_EMPTY",
        true,
        url,
        "link(s) have no accessible text",
        &hits.empty,
    );
    report(
        out,
        "LINK_ANCHOR_GENERIC",
        false,
        url,
        "link(s) use generic anchor text",
        &hits.generic,
    );
    report(
        out,
        "LINK_NOFOLLOW_INTERNAL",
        true,
        url,
        "internal link(s) use rel=nofollow",
        &hits.nofollow,
    );
    report(
        out,
        "LINK_HTTPS_DOWNGRADE",
        true,
        url,
        "link(s) point to http:// from an https page",
        &hits.downgrade,
    );
    report(
        out,
        "LINK_INVALID_HREF",
        true,
        url,
        "link(s) have an empty, javascript: or malformed href",
        &hits.invalid,
    );
    report(
        out,
        "LINK_WHITESPACE_HREF",
        true,
        url,
        "href(s) have whitespace inside the value",
        &hits.whitespace,
    );
    report(
        out,
        "LINK_NON_HTTP_PROTOCOL",
        true,
        url,
        "link(s) use a non-HTTP protocol",
        &hits.non_http,
    );
    report(
        out,
        "LINK_LOCALHOST_HREF",
        true,
        url,
        "link(s) point to localhost",
        &hits.localhost,
    );
    report(
        out,
        "LINK_FILE_PROTOCOL_HREF",
        true,
        url,
        "link(s) point to a local file",
        &hits.local_file,
    );
    report(
        out,
        "LINK_TEL_MAILTO_FORMAT",
        true,
        url,
        "tel: or mailto: link(s) have an invalid value",
        &hits.tel_mail,
    );
    report(
        out,
        "LINK_ONCLICK_NAV",
        true,
        url,
        "navigation(s) use onclick instead of an href",
        &hits.onclick,
    );

    if internal_anchors > 100 {
        let message = format!("{internal_anchors} internal links on the page (limit 100)");
        out.push(flag(
            "links",
            "LINK_EXCESSIVE_LINKS",
            message,
            Some(url),
            true,
        ));
    }
    if external.len() > 100 {
        let message = format!("{} external links on the page (limit 100)", external.len());
        out.push(flag(
            "links",
            "LINK_EXTERNAL_COUNT",
            message,
            Some(url),
            true,
        ));
    }

    let outgoing = internal_edges(p)
        .iter()
        .filter(|e| Some(&e.to) != own.as_ref())
        .count();
    let path = path_of(url).to_ascii_lowercase();
    let excluded = [
        "/thank-you",
        "/confirmation",
        "/download",
        "/success",
        "/submitted",
    ]
    .iter()
    .any(|p| path.contains(p));
    if outgoing == 0 && !excluded {
        let message = "Page has no outgoing internal links (dead end)".to_string();
        out.push(flag("links", "LINK_DEAD_END", message, Some(url), true));
    }
}

/// A scheme (`http`, `mailto`, `ftp`...) at the start of a lowercase href, if there is one.
fn scheme_of(s: &str) -> Option<&str> {
    let (head, _) = s.split_once(':')?;
    let valid = !head.is_empty()
        && head.len() <= 20
        && head.starts_with(|c: char| c.is_ascii_alphabetic())
        && head
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then_some(head)
}

fn is_windows_path(s: &str) -> bool {
    s.starts_with("\\\\") || s.get(1..3) == Some(":\\")
}

/// Whether a lowercase tel: or mailto: href has a value no phone or mail client can use.
fn tel_mailto_invalid(lower: &str) -> bool {
    if let Some(v) = lower.strip_prefix("tel:") {
        let v = v.trim();
        let has_digit = v.chars().any(|c| c.is_ascii_digit() || c == '+');
        return !has_digit || v.chars().count() < 7;
    }
    if let Some(v) = lower.strip_prefix("mailto:") {
        let addr = v.split('?').next().unwrap_or("").trim();
        if addr.is_empty() {
            return !v.starts_with('?');
        }
        return match addr.split_once('@') {
            Some((_, host)) => !host.contains('.'),
            None => true,
        };
    }
    false
}

/// Start page only: local stylesheets, scripts and icons that answered 4xx or 5xx.
fn broken_resources(inputs: &SiteInputs, url: &str, out: &mut Vec<Finding>) {
    use super::AssetKind;
    let hits: Vec<String> = inputs
        .probes
        .assets
        .iter()
        .filter(|a| {
            matches!(
                a.kind,
                AssetKind::Script | AssetKind::Stylesheet | AssetKind::Icon
            )
        })
        .filter(|a| a.probe.status >= 400 && same_site(&a.probe.url, url))
        .map(|a| format!("{} ({})", a.probe.url, a.probe.status))
        .collect();
    report(
        out,
        "LINK_BROKEN_RESOURCE",
        true,
        url,
        "same-site script, stylesheet or icon(s) return an error",
        &hits,
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Site-level link rules
// ─────────────────────────────────────────────────────────────────────────────

/// One internal link pointing at a page, as seen from the page that holds it.
pub(super) struct Inbound {
    pub nofollow: bool,
    pub chrome: bool,
    pub text: String,
}

fn inbound_map(site: &Site) -> HashMap<String, Vec<Inbound>> {
    let mut map: HashMap<String, Vec<Inbound>> = HashMap::new();
    for p in &site.pages {
        let Some(own) = p.key() else { continue };
        for e in internal_edges(p) {
            if e.to == own || !site.index.contains_key(&e.to) {
                continue;
            }
            map.entry(e.to).or_default().push(Inbound {
                nofollow: e.nofollow,
                chrome: e.chrome,
                text: e.text,
            });
        }
    }
    map
}

/// Shortest click distance from the start page, over followed links between crawled pages.
fn click_depths(site: &Site, start: &str) -> HashMap<String, usize> {
    let mut adj: HashMap<String, Vec<String>> = HashMap::new();
    for p in &site.pages {
        let Some(own) = p.key() else { continue };
        let targets: Vec<String> = internal_edges(p)
            .into_iter()
            .filter(|e| !e.nofollow && e.to != own && site.index.contains_key(&e.to))
            .map(|e| e.to)
            .collect();
        adj.insert(own, targets);
    }
    let mut depth = HashMap::new();
    if !site.index.contains_key(start) {
        return depth;
    }
    depth.insert(start.to_string(), 0usize);
    let mut queue = VecDeque::from([start.to_string()]);
    while let Some(key) = queue.pop_front() {
        let Some(&d) = depth.get(&key) else { continue };
        for next in adj.get(&key).into_iter().flatten() {
            if !depth.contains_key(next) {
                depth.insert(next.clone(), d + 1);
                queue.push_back(next.clone());
            }
        }
    }
    depth
}

fn site_link_rules(site: &Site, out: &mut Vec<Finding>) {
    let start = site.start_key();
    let inbound = inbound_map(site);
    if site.pages.len() >= 2 {
        for p in &site.pages {
            let Some(key) = p.key() else { continue };
            if start.as_deref() == Some(key.as_str()) || noindex(p.page) {
                continue;
            }
            let url = p.page.url.as_str();
            let inb: &[Inbound] = inbound.get(&key).map_or(&[][..], Vec::as_slice);
            if inb.is_empty() {
                let message = "No other crawled page links to this page".to_string();
                out.push(flag("links", "LINK_ORPHAN_PAGE", message, Some(url), true));
                continue;
            }
            let follow: Vec<&Inbound> = inb.iter().filter(|i| !i.nofollow).collect();
            if follow.is_empty() {
                let message = format!("All {} inbound internal link(s) are nofollow", inb.len());
                out.push(flag(
                    "links",
                    "LINK_INBOUND_ALL_NOFOLLOW",
                    message,
                    Some(url),
                    true,
                ));
                continue;
            }
            if follow.len() == 1 {
                let message = "Only one followed internal link points to this page".to_string();
                out.push(flag("links", "LINK_WEAK_INBOUND", message, Some(url), true));
            }
            if follow.len() < inb.len() {
                let message = "Inbound links mix followed and nofollowed links".to_string();
                out.push(flag(
                    "links",
                    "LINK_INBOUND_MIXED_FOLLOW",
                    message,
                    Some(url),
                    false,
                ));
            }
            if follow.iter().all(|i| is_generic(&i.text)) {
                let message = format!(
                    "All {} followed inbound link(s) use generic anchor text",
                    follow.len()
                );
                out.push(flag(
                    "links",
                    "LINK_INBOUND_GENERIC_ANCHORS",
                    message,
                    Some(url),
                    true,
                ));
            }
            if follow.iter().all(|i| i.chrome) {
                let message = "Page is linked only from nav, header, footer or aside".to_string();
                out.push(flag(
                    "links",
                    "LINK_CHROME_ONLY_INBOUND",
                    message,
                    Some(url),
                    true,
                ));
            }
        }

        if let Some(start) = start.as_deref() {
            let depths = click_depths(site, start);
            for p in &site.pages {
                let Some(key) = p.key() else { continue };
                let Some(&d) = depths.get(&key) else { continue };
                if d > 3 && !noindex(p.page) {
                    let message = format!("Page is {d} clicks from the start page (limit 3)");
                    out.push(flag(
                        "links",
                        "LINK_CLICK_DEPTH",
                        message,
                        Some(p.page.url.as_str()),
                        true,
                    ));
                }
            }
        }
        nav_divergence(site, out);
    }
    fragments(site, out);
}

/// A link to `#id` must find that id on the page it names, when that page was crawled.
fn fragments(site: &Site, out: &mut Vec<Finding>) {
    let mut seen: HashSet<(String, String, String)> = HashSet::new();
    for p in &site.pages {
        let url = p.page.url.as_str();
        for e in internal_edges(p) {
            let Some(frag) = e.fragment.as_deref() else {
                continue;
            };
            let decoded = scan::percent_decode(frag);
            if decoded.is_empty()
                || decoded.eq_ignore_ascii_case("top")
                || decoded.starts_with(|c: char| c == '!' || c == '/')
            {
                continue;
            }
            let Some(target) = site.by_key(&e.to) else {
                continue;
            };
            if target.ids.contains(frag) || target.ids.contains(&decoded) {
                continue;
            }
            if seen.insert((url.to_string(), e.to.clone(), decoded.clone())) {
                let message = format!(
                    "Link to #{decoded} on {}, but that page has no element with that id",
                    e.to
                );
                out.push(flag(
                    "links",
                    "LINK_BROKEN_FRAGMENT",
                    message,
                    Some(url),
                    true,
                ));
            }
        }
    }
}

/// Pages whose header, navigation and footer links miss links that most pages carry.
fn nav_divergence(site: &Site, out: &mut Vec<Finding>) {
    let mut judged: Vec<(&str, String, BTreeSet<String>)> = Vec::new();
    for p in &site.pages {
        let Some(own) = p.key() else { continue };
        let set: BTreeSet<String> = internal_edges(p)
            .into_iter()
            .filter(|e| e.chrome && e.to != own && e.fragment.is_none())
            .map(|e| e.to)
            .collect();
        if !set.is_empty() {
            judged.push((p.page.url.as_str(), own, set));
        }
    }
    if judged.len() < 10 {
        return;
    }
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, _, set) in &judged {
        for link in set {
            *count.entry(link.as_str()).or_default() += 1;
        }
    }
    let norm: BTreeSet<&str> = count
        .iter()
        .filter(|&(_, &c)| c * 10 >= judged.len() * 8)
        .map(|(k, _)| *k)
        .collect();
    if norm.is_empty() {
        return;
    }
    for (url, own, set) in &judged {
        let url: &str = url;
        let missing: Vec<&str> = norm
            .iter()
            .copied()
            .filter(|k| !set.contains(*k) && *k != own.as_str())
            .collect();
        if !missing.is_empty() {
            let message = format!(
                "Navigation lacks {} link(s) that most pages carry, e.g. {}",
                missing.len(),
                missing
                    .iter()
                    .take(3)
                    .copied()
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            out.push(flag(
                "links",
                "LINK_NAV_DIVERGENT",
                message,
                Some(url),
                true,
            ));
        }
    }
}

/// Anchor-text rules that compare links across the crawl: the generic share of the site, anchors
/// that point at different pages, and anchors that share no word with their destination.
fn anchor_rules(site: &Site, out: &mut Vec<Finding>) {
    generic_density(site, out);
    anchor_conflicts(site, out);
    anchor_mismatch(site, out);
}

fn generic_density(site: &Site, out: &mut Vec<Finding>) {
    let (mut total, mut generic) = (0usize, 0usize);
    for p in &site.pages {
        let own = p.key();
        for e in internal_edges(p) {
            if e.chrome
                || e.nofollow
                || e.text.is_empty()
                || e.fragment.is_some()
                || Some(&e.to) == own.as_ref()
            {
                continue;
            }
            total += 1;
            if is_generic(&e.text) {
                generic += 1;
            }
        }
    }
    if total >= 30 && generic * 5 >= total {
        let message = format!(
            "{:.1}% of internal content anchors are generic ({generic} of {total})",
            100.0 * generic as f64 / total as f64
        );
        out.push(flag(
            "links",
            "LINK_GENERIC_ANCHOR_DENSITY",
            message,
            None,
            true,
        ));
    }
}

fn anchor_conflicts(site: &Site, out: &mut Vec<Finding>) {
    if site.pages.len() < 10 {
        return;
    }
    // anchor text -> destination -> pages that link there with that text
    let mut by_anchor: BTreeMap<String, BTreeMap<String, BTreeSet<String>>> = BTreeMap::new();
    for p in &site.pages {
        let own = p.key();
        for e in internal_edges(p) {
            if e.chrome || e.nofollow || e.fragment.is_some() || Some(&e.to) == own.as_ref() {
                continue;
            }
            let anchor = e.text.to_ascii_lowercase();
            if anchor.is_empty()
                || is_generic(&anchor)
                || CONVENTIONAL_ANCHORS.contains(&anchor.as_str())
            {
                continue;
            }
            by_anchor
                .entry(anchor)
                .or_default()
                .entry(e.to)
                .or_default()
                .insert(p.page.url.clone());
        }
    }
    for (anchor, dests) in &by_anchor {
        let sources: BTreeSet<&String> = dests.values().flatten().collect();
        let total = sources.len();
        if total < 2 || dests.len() < 2 {
            continue;
        }
        let Some((top, top_sources)) = dests.iter().max_by_key(|(_, s)| s.len()) else {
            continue;
        };
        if top_sources.len() * 10 < total * 7 {
            continue;
        }
        for (dest, srcs) in dests.iter().filter(|(d, _)| *d != top) {
            for src in srcs {
                let message = format!(
                    "Anchor \"{anchor}\" links to {dest}, but {} of {total} pages using it link to {top}",
                    top_sources.len()
                );
                out.push(flag(
                    "links",
                    "LINK_ANCHOR_TARGET_CONFLICT",
                    message,
                    Some(src.as_str()),
                    false,
                ));
            }
        }
    }
}

fn anchor_mismatch(site: &Site, out: &mut Vec<Finding>) {
    for p in &site.pages {
        let own = p.key();
        let mut by_target: BTreeMap<String, String> = BTreeMap::new();
        for e in internal_edges(p) {
            if e.chrome || e.nofollow || e.fragment.is_some() || Some(&e.to) == own.as_ref() {
                continue;
            }
            let combined = by_target.entry(e.to).or_default();
            combined.push(' ');
            combined.push_str(&e.text);
        }
        for (to, text) in by_target {
            let Some(target) = site.by_key(&to) else {
                continue;
            };
            let anchor = words(&text);
            if anchor.is_empty() {
                continue;
            }
            let destination = target_words(target.page);
            let shares = anchor
                .iter()
                .any(|a| destination.iter().any(|d| words_match(a, d)));
            if !shares {
                let message = format!(
                    "Links to {to} use anchor text \"{}\", which shares no word with that page's title, H1 or URL",
                    text.trim()
                );
                out.push(flag(
                    "links",
                    "LINK_ANCHOR_MISMATCH",
                    message,
                    Some(p.page.url.as_str()),
                    false,
                ));
            }
        }
    }
}

/// Words of a destination page: its title, its first H1 and its path.
fn target_words(page: &CrawledPage) -> Vec<String> {
    let mut out = words(&page.analysis.title);
    if let Some(h1) = page.analysis.headings.iter().find(|h| h.level == 1) {
        out.extend(words(&h1.text));
    }
    out.extend(words(path_of(&page.url)));
    out
}

/// Lowercase words of a text, without stop words. A hyphenated run also counts as one joined word.
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.split_whitespace() {
        let lower = raw.to_lowercase();
        for part in lower.split(|c: char| !c.is_alphanumeric()) {
            if part.len() >= 2 && !STOP_WORDS.contains(&part) {
                out.push(part.to_string());
            }
        }
        if lower.contains('-') {
            let joined: String = lower.chars().filter(|c| c.is_alphanumeric()).collect();
            if joined.len() >= 2 {
                out.push(joined);
            }
        }
    }
    out
}

/// Two words match when equal, or when the shorter has at least three characters and the longer
/// starts with it and has at most three more.
fn words_match(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short.len() >= 3 && long.starts_with(short) && long.len() - short.len() <= 3
}

#[cfg(test)]
mod tests;
