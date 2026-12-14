//! Hop-by-hop redirect chains, external link statuses, subresource probes for every page, image natural sizes, and Open Graph image probes.
//!
//! Contract: this file owns `LinkScanFacts` and `collect`. Add fields to `LinkScanFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.
//!
//! Requests all go through `cx.backend`, one hop at a time, and every URL is requested at most once
//! (`trace::Tracer` caches hops and traces). The collector makes at most `trace::REQUEST_BUDGET`
//! requests; when the budget is spent the remaining facts are left out and `budget_exhausted` is set.
//! Nothing here judges a fact. Rules in `crate::seo_rules` read these facts.

mod css;
mod html;
mod refs;
mod scan;
mod sniff;
#[cfg(test)]
mod tests;
mod trace;

use super::ProbeCx;
use crate::crawl_plan::{host_of, normalize};
use crate::seo_audit::CrawledPage;
use refs::{percent_decode, resolve_ref, split_fragment, strip_fragment};
use scan::{PageScan, RawAnchor, SubMarkup};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::Instant;
use trace::{Trace, Tracer, EXTERNAL_TIMEOUT_MS, REQUEST_BUDGET, REQUEST_TIMEOUT_MS};

/// Internal link targets whose redirect chains are traced.
const INTERNAL_TARGET_CAP: usize = 500;
/// Distinct anchor texts kept per inbound target.
const INBOUND_TEXT_CAP: usize = 20;
/// Mobile alternate links traced across all pages.
const MOBILE_ALTERNATE_CAP: usize = 100;

/// One request in a redirect chain.
#[derive(Debug, Clone)]
pub struct Hop {
    /// The URL that was requested.
    pub url: String,
    /// Its response status.
    pub status: u16,
    /// For `http`, the raw `Location` header. For `meta-refresh` and `js`, the resolved target.
    pub location: Option<String>,
    /// `http` for a 3xx `Location`, `meta-refresh` for a `<meta http-equiv="refresh">` in a 2xx HTML body,
    /// `js` for a one-line inline script redirect in a 2xx HTML body.
    pub kind: &'static str,
}

/// The chain of one traced URL. Empty `hops` when the URL answers without redirecting.
#[derive(Debug, Clone)]
pub struct RedirectChain {
    /// The URL traced.
    pub start: String,
    /// Each hop in order, at most 10.
    pub hops: Vec<Hop>,
    /// Where the chain ended.
    pub final_url: String,
    /// Status of the last response received; 0 when a request failed.
    pub final_status: u16,
    /// True when a hop led back to a URL already in the chain.
    pub loop_detected: bool,
    /// Why the trace stopped early on a failed request or the budget, when it did.
    pub error: Option<String>,
}

/// One external link target, traced through its redirects.
#[derive(Debug, Clone)]
pub struct ExternalLinkFact {
    /// The link target, fragment removed.
    pub url: String,
    /// Status of the last response; 0 when the request failed.
    pub status: u16,
    pub final_url: String,
    /// Redirects followed.
    pub hops: usize,
    /// Why the request failed, or `redirect loop`. `None` otherwise.
    pub error: Option<String>,
    /// Crawled pages whose raw HTML links to the target, in crawl order.
    pub sources: Vec<String>,
}

/// One `<a>` element of a crawled page.
#[derive(Debug, Clone, Default)]
pub struct AnchorFact {
    /// The page the anchor is on.
    pub page: String,
    /// The `href` as written, trimmed. Empty when the attribute is missing.
    pub href: String,
    /// Text content, collapsed, at most 300 characters. Empty for image-only anchors.
    pub text: String,
    /// Lowercase `rel` tokens; empty when absent.
    pub rel: Vec<String>,
    /// The resolved absolute target without fragment. `None` for empty, `#`, `mailto:`, `javascript:` and similar.
    /// A fragment-only href targets the page itself. This is not the `target` attribute.
    pub target: Option<String>,
    /// True when the target is on the start URL's host.
    pub is_internal: bool,
    /// Inside a `<nav>` or `<header>` element.
    pub in_nav: bool,
    /// Inside a `<footer>` element.
    pub in_footer: bool,
    /// Inside a `<main>` or `<article>` element.
    pub in_main: bool,
    pub has_onclick: bool,
    pub aria_label: Option<String>,
    pub title: Option<String>,
    /// `Some(alt)` when the anchor contains an `<img>` (`alt` is empty when the image has none). `None` otherwise.
    pub wraps_image_alt: Option<String>,
}

/// Every followed or nofollowed link to one internal target, across all crawled pages.
#[derive(Debug, Clone)]
pub struct InboundFact {
    /// The target, normalized as the crawl normalizes URLs.
    pub url: String,
    /// Anchors that point at the target.
    pub total: usize,
    /// Anchors without `rel="nofollow"`.
    pub followed: usize,
    pub nofollow: usize,
    /// True when every anchor that points at the target sits in a `<nav>` or `<header>`.
    pub from_nav_only: bool,
    /// Distinct non-empty anchor texts, at most 20, in first-seen order.
    pub anchor_texts: Vec<String>,
}

/// A link with a `#fragment` whose target page was crawled.
#[derive(Debug, Clone)]
pub struct FragmentFact {
    /// The page the link is on.
    pub page: String,
    /// The `href` as written.
    pub href: String,
    /// The target page, normalized, without fragment.
    pub target_page: String,
    /// The fragment as written, without `#`.
    pub fragment: String,
    /// True when the target page has an element with this `id`, or an `<a name>` with it.
    /// `top` always exists. Percent-encoded fragments match their decoded form too.
    pub exists: bool,
}

/// One subresource reference of a crawled page, probed once per URL.
#[derive(Debug, Clone, Default)]
pub struct AssetFact {
    /// The first crawled page that references the URL.
    pub page: String,
    /// `image`, `script`, `stylesheet`, `font`, `icon`, `video`, `audio`, `iframe`, `preload` or `manifest`.
    pub kind: &'static str,
    /// The referenced URL, resolved, without fragment.
    pub url: String,
    /// Status of the last response; 0 when the request failed.
    pub status: u16,
    pub final_url: String,
    /// Redirects followed.
    pub hops: usize,
    pub content_type: Option<String>,
    /// The `Content-Length` header of the last response.
    pub content_length: Option<u64>,
    /// Length of the body received.
    pub body_bytes: u64,
    pub content_encoding: Option<String>,
    pub cache_control: Option<String>,
    /// True when the response has an `ETag` header.
    pub etag: bool,
    /// True when the response has a `Last-Modified` header.
    pub last_modified: bool,
    /// True when the URL is on the start URL's origin host.
    pub same_origin: bool,
    /// Milliseconds from when the page's asset probing began to the first request of this asset.
    /// Negative when the answer was cached from an earlier phase of the collector. None when the
    /// request budget was spent first.
    pub start_ms: Option<f64>,
    /// Milliseconds from the request start to the response head of the last response. None on
    /// the native backend: the transport reads the whole body before it returns, so no head time
    /// is observable. Also None on any backend that reports none.
    pub ttfb_ms: Option<f64>,
    /// From the first request to the end of the last response, redirects included. None when the
    /// budget was spent first.
    pub duration_ms: Option<f64>,
    /// `http/1.0`, `http/1.1`, `h2` or `h3`, from the last response's HTTP version on the native
    /// backend. None on backends that report none, and on the curl proxy route.
    pub protocol: Option<String>,
    /// Response headers of the last response, in response order: at most 40, names lowercased,
    /// values at most 300 characters. A `set-cookie` value keeps its name and the attributes
    /// Secure, HttpOnly, SameSite, Path, Domain, Max-Age, Expires and Partitioned; the cookie value
    /// is `<redacted>`. Empty when the request failed.
    pub headers: Vec<(String, String)>,
    /// Every `Set-Cookie` value of the last response, at most 20, redacted as in `headers`: the
    /// cookie value is `<redacted>`, and only the name and the listed attributes remain.
    pub set_cookie: Vec<String>,
    /// The URL that referenced this asset, when it was not the page: the stylesheet for an
    /// `@import` or a `@font-face` source. None for page references and inline style.
    pub initiator: Option<String>,
    /// The element that first referenced the URL sits inside `<head>`.
    pub in_head: bool,
    /// The referencing element's `media` attribute (stylesheets).
    pub media: Option<String>,
    /// The referencing element has `async`.
    pub is_async: bool,
    /// The referencing element has `defer`.
    pub is_defer: bool,
    /// The referencing element has `type="module"`.
    pub is_module: bool,
    /// The referencing element's lowercase `rel`, for example `preload` or `stylesheet`.
    pub rel: Option<String>,
    /// The referencing element's lowercase `as`, for example `font` or `style`.
    pub as_attr: Option<String>,
    /// The referencing element's lowercase `fetchpriority`.
    pub fetchpriority: Option<String>,
    /// The referencing element's lowercase `crossorigin`; an empty attribute reads as `anonymous`.
    pub crossorigin: Option<String>,
}

/// One `<link rel="preconnect">` or `<link rel="dns-prefetch">`. Never fetched.
#[derive(Debug, Clone)]
pub struct HintFact {
    /// The page whose head declares the hint.
    pub page: String,
    /// `preconnect` or `dns-prefetch`.
    pub rel: &'static str,
    /// The resolved origin or URL. The href as written when it does not resolve.
    pub href: String,
    /// The link has a `crossorigin` attribute.
    pub crossorigin: bool,
}

/// One `<link rel="alternate" media="...">` of a crawled page, traced like the other internal targets.
#[derive(Debug, Clone)]
pub struct MobileAlternateFact {
    /// The page that declares the alternate.
    pub page: String,
    /// The resolved alternate URL.
    pub href: String,
    /// The `media` attribute as written.
    pub media: String,
    /// Status of the last response; 0 when the request failed or the budget was spent.
    pub status: u16,
    /// Where the redirects of the alternate ended.
    pub final_url: String,
    /// The canonical the alternate's last response declares, resolved. None when it declares none,
    /// when it is not HTML, or when the response is a redirect.
    pub canonical_back: Option<String>,
}

/// One `<iframe>` of a crawled page. Never fetched; the iframe source is probed as an asset too.
#[derive(Debug, Clone)]
pub struct IframeFact {
    /// The page that contains the iframe.
    pub page: String,
    /// The resolved `src`. The value as written when it does not resolve.
    pub src: String,
    /// The `title` attribute, when non-empty.
    pub title: Option<String>,
    /// The lowercase `loading` attribute, when non-empty.
    pub loading: Option<String>,
}

/// An asset queued for probing: where it was referenced and how.
struct Pending {
    page: String,
    kind: &'static str,
    url: String,
    initiator: Option<String>,
    markup: SubMarkup,
}

/// The asset queue: first reference wins, and at most `cap` distinct URLs are ever queued.
struct AssetQueue {
    queue: VecDeque<Pending>,
    seen: HashSet<String>,
    cap: usize,
}

impl AssetQueue {
    fn offer(&mut self, pending: Pending) {
        if self.seen.len() < self.cap && self.seen.insert(pending.url.clone()) {
            self.queue.push_back(pending);
        }
    }
}

/// The attributes an element declares for one image candidate.
#[derive(Debug, Clone)]
pub struct ImageUse {
    pub page: String,
    pub width_attr: Option<String>,
    pub height_attr: Option<String>,
    pub alt: Option<String>,
    pub loading: Option<String>,
    pub decoding: Option<String>,
    pub fetchpriority: Option<String>,
    /// The element has a `srcset` attribute.
    pub srcset: bool,
    /// The element has a `sizes` attribute.
    pub sizes: bool,
    /// The candidate sits in a `<picture>`.
    pub in_picture: bool,
    /// The `<img>` sits in a `<figure>` that has a `<figcaption>`.
    pub in_figure_with_caption: bool,
}

/// One image (`image` or `icon` subresource) with its natural size read from its bytes.
#[derive(Debug, Clone)]
pub struct ImageFact {
    /// The referenced URL.
    pub url: String,
    /// Status of the last response; 0 when the request failed.
    pub status: u16,
    /// Length of the body received.
    pub bytes: u64,
    /// From the magic bytes: `jpeg`, `png`, `gif`, `webp`, `avif`, `svg`, `ico` or `bmp`. `None` when unrecognised or not fetched.
    pub format: Option<&'static str>,
    /// Natural width and height: from the decoder, or from the header when the decoder does not
    /// support the format. `None` when neither works, or when the body is over 4 MiB and not a
    /// format with a header size.
    pub natural_width: Option<u32>,
    pub natural_height: Option<u32>,
    /// True for an animated GIF, APNG or animated WebP. `None` where not checked.
    pub animated: Option<bool>,
    /// Every element of every crawled page that declares this URL as an image candidate.
    pub declared: Vec<ImageUse>,
}

/// One `og:image`, `og:image:url`, `og:image:secure_url`, `twitter:image` or `twitter:image:src` of a page.
#[derive(Debug, Clone)]
pub struct OgImageFact {
    /// The page whose head declares the image.
    pub page: String,
    /// The resolved image URL.
    pub url: String,
    /// Status of the last response; 0 when the request failed.
    pub status: u16,
    /// Length of the body received.
    pub bytes: u64,
    pub natural_width: Option<u32>,
    pub natural_height: Option<u32>,
    pub format: Option<&'static str>,
    /// From `og:image:width`. Only set on the page's first `og:image`.
    pub declared_width: Option<u32>,
    /// From `og:image:height`. Only set on the page's first `og:image`.
    pub declared_height: Option<u32>,
}

/// One `<form>` of a crawled page. Forms are never submitted.
#[derive(Debug, Clone)]
pub struct FormFact {
    pub page: String,
    /// The action resolved to an absolute URL. The page URL when the action is empty. `None` when the attribute is missing.
    /// An action that does not resolve to http(s) is kept as written.
    pub action: Option<String>,
    /// Lowercase; `get` when absent.
    pub method: String,
    /// Status of the action URL after redirects, for GET forms only. `None` for other methods, missing actions,
    /// failed requests and budget exhaustion. For an action equal to the page itself, the page's crawled status.
    pub action_status: Option<u16>,
    /// An `<input type="password">` is inside the form.
    pub has_password: bool,
    /// Names of the controls inside the form, in order.
    pub input_names: Vec<String>,
    /// A known bot-challenge widget or marker is inside the form.
    pub has_captcha_marker: bool,
}

/// See the module doc. Every field is empty or `None` when the fact was not collected.
#[derive(Debug, Clone, Default)]
pub struct LinkScanFacts {
    /// Why collection failed or was skipped, when it was. Set only when the start URL has no host.
    pub error: Option<String>,
    /// Redirect chains of the start URL, the http:// root, the www/non-www twin root, every crawled
    /// page, every internal link target (at most 500), every canonical and hreflang target, and every
    /// subresource URL. Empty when the request budget was spent before the first trace.
    pub chains: Vec<RedirectChain>,
    /// External link targets (http and https, at most `max_external_links`), each traced with a 10 s timeout.
    /// Empty when the page has no external links.
    pub external: Vec<ExternalLinkFact>,
    /// Every `<a>` of every crawled page, in page order then document order (at most 5000 per page).
    /// Empty when no page has HTML.
    pub anchors: Vec<AnchorFact>,
    /// One entry per internal target that some anchor links to, sorted by URL. Empty when there are no internal links.
    pub inbound: Vec<InboundFact>,
    /// Breadth-first click depth from the start page over followed internal links, as `(normalized url, depth)`,
    /// sorted by depth then URL. Only crawled pages contribute links. Empty when the start URL does not normalize.
    pub click_depth: Vec<(String, u32)>,
    /// Links with a non-empty `#fragment` whose target page was crawled. Empty when there are none.
    pub fragments: Vec<FragmentFact>,
    /// Subresources of every crawled page, deduplicated by URL, at most `max_assets`. Empty when no page references any.
    pub assets: Vec<AssetFact>,
    /// One entry per `image` or `icon` asset, with the declarations that reference it. Empty when none.
    pub images: Vec<ImageFact>,
    /// `og:image` and `twitter:image` of every crawled page. Empty when no page declares one.
    pub og_images: Vec<OgImageFact>,
    /// Every `<form>` of every crawled page. Empty when no page has a form.
    pub forms: Vec<FormFact>,
    /// PDF link targets that answered with 2xx, as `(url, bytes)`. The size is `Content-Length` when present,
    /// else the body length. Empty when no PDF link answers with 2xx.
    pub pdfs: Vec<(String, u64)>,
    /// Every `preconnect` and `dns-prefetch` hint of every crawled page, not fetched. Empty when none.
    pub hints: Vec<HintFact>,
    /// Every `<link rel="alternate" media>` of every crawled page, traced. Empty when none.
    pub mobile_alternates: Vec<MobileAlternateFact>,
    /// Every `<iframe>` of every crawled page, not fetched. Empty when none.
    pub iframes: Vec<IframeFact>,
    /// True when at least one internal link target was never crawled. The crawl's page limit is not passed to
    /// collectors, so this does not tell a capped crawl apart from links to non-HTML resources the crawl skipped.
    pub crawl_capped: bool,
    /// Distinct normalized internal link targets that the crawl never fetched.
    pub uncrawled_internal_targets: usize,
    /// Requests made by this collector (every hop counts).
    pub requests_made: usize,
    /// Wall-clock time of the collection.
    pub elapsed_ms: u64,
    /// True when the request budget was spent. Facts after that point are missing.
    pub budget_exhausted: bool,
}

/// One crawled page, read once.
struct Doc {
    url: String,
    key: Option<String>,
    /// The page's `<base href>` resolved against its URL, or the URL itself.
    base: String,
    status: u16,
    scan: PageScan,
    /// Canonical and hreflang targets, resolved.
    extra: Vec<String>,
}

impl Doc {
    fn new(page: &CrawledPage) -> Doc {
        let scan = scan::scan(&page.html);
        let base = scan
            .base_href
            .as_deref()
            .and_then(|h| resolve_ref(&page.url, h))
            .unwrap_or_else(|| page.url.clone());
        let mut extra: Vec<String> = Vec::new();
        if let Some(canonical) = page.analysis.canonical.as_deref() {
            extra.extend(resolve_ref(&base, canonical));
        }
        for (_, href) in &page.analysis.hreflang {
            extra.extend(resolve_ref(&base, href));
        }
        Doc {
            url: page.url.clone(),
            key: normalize(&page.url),
            base,
            status: page.status,
            scan,
            extra,
        }
    }
}

/// Everything read from the anchors before any request is made.
#[derive(Default)]
struct LinkIndex {
    internal_order: Vec<String>,
    internal_keys: BTreeSet<String>,
    /// `(target, page url)` for each external anchor.
    externals: Vec<(String, String)>,
    pdf_targets: Vec<String>,
    /// Followed internal links: normalized source page to normalized targets.
    edges: BTreeMap<String, BTreeSet<String>>,
    inbound: BTreeMap<String, Acc>,
}

#[derive(Default)]
struct Acc {
    total: usize,
    followed: usize,
    nofollow: usize,
    all_nav: bool,
    texts: Vec<String>,
}

/// Hop-by-hop redirect chains, external link statuses, subresource probes for every page, image natural sizes, and Open Graph image probes.
pub fn collect(cx: &ProbeCx<'_>, pages: &[CrawledPage]) -> LinkScanFacts {
    collect_with_budget(cx, pages, REQUEST_BUDGET)
}

fn collect_with_budget(cx: &ProbeCx<'_>, pages: &[CrawledPage], budget: usize) -> LinkScanFacts {
    let started = Instant::now();
    let mut facts = LinkScanFacts::default();
    let host = host_of(cx.start);
    if host.is_empty() {
        facts.error = Some("start URL has no host".to_string());
        return facts;
    }
    let mut tr = Tracer::new(cx.rt, cx.backend, budget);
    let docs: Vec<Doc> = pages.iter().map(Doc::new).collect();
    let mut doc_index: HashMap<String, usize> = HashMap::new();
    for (i, doc) in docs.iter().enumerate() {
        if let Some(key) = &doc.key {
            doc_index.entry(key.clone()).or_insert(i);
        }
    }
    let crawled: HashSet<String> = doc_index.keys().cloned().collect();

    // Anchors, fragments, inbound links and the click graph: no requests.
    let idx = index_links(&docs, &host, &doc_index, &mut facts);
    facts.uncrawled_internal_targets = idx
        .internal_keys
        .iter()
        .filter(|k| !crawled.contains(*k))
        .count();
    facts.crawl_capped = facts.uncrawled_internal_targets > 0;
    facts.inbound = idx
        .inbound
        .iter()
        .map(|(url, acc)| InboundFact {
            url: url.clone(),
            total: acc.total,
            followed: acc.followed,
            nofollow: acc.nofollow,
            from_nav_only: acc.all_nav && acc.total > 0,
            anchor_texts: acc.texts.clone(),
        })
        .collect();
    facts.click_depth = click_depth(&idx.edges, cx.start);

    // Preconnect hints and iframes: read from the markup, nothing requested.
    for doc in &docs {
        for hint in &doc.scan.hints {
            facts.hints.push(HintFact {
                page: doc.url.clone(),
                rel: hint.rel,
                href: resolve_ref(&doc.base, &hint.raw).unwrap_or_else(|| hint.raw.clone()),
                crossorigin: hint.crossorigin,
            });
        }
        for iframe in &doc.scan.iframes {
            facts.iframes.push(IframeFact {
                page: doc.url.clone(),
                src: resolve_ref(&doc.base, &iframe.src).unwrap_or_else(|| iframe.src.clone()),
                title: iframe.title.clone(),
                loading: iframe.loading.clone(),
            });
        }
    }

    // Mobile alternates: traced with the chains, at most `MOBILE_ALTERNATE_CAP` links.
    let mut alternates: Vec<(String, String, String)> = Vec::new();
    for doc in &docs {
        for alt in &doc.scan.alternates {
            if alternates.len() >= MOBILE_ALTERNATE_CAP {
                break;
            }
            let Some(url) = resolve_ref(&doc.base, &alt.href) else {
                continue;
            };
            if url.starts_with("http://") || url.starts_with("https://") {
                alternates.push((doc.url.clone(), url, alt.media.clone()));
            }
        }
    }

    // Redirect chains of the start, its roots, the crawled pages and the link targets.
    let mut chained: HashSet<String> = HashSet::new();
    let mut chain_urls: Vec<String> = vec![cx.start.to_string(), format!("http://{host}/")];
    if let Some((scheme, bare)) = cx.origin.split_once("://") {
        let twin = match bare.strip_prefix("www.") {
            Some(rest) => rest.to_string(),
            None => format!("www.{bare}"),
        };
        chain_urls.push(format!("{scheme}://{twin}/"));
    }
    chain_urls.extend(docs.iter().map(|d| d.url.clone()));
    chain_urls.extend(idx.internal_order.iter().take(INTERNAL_TARGET_CAP).cloned());
    chain_urls.extend(alternates.iter().map(|(_, url, _)| url.clone()));
    chain_urls.extend(docs.iter().flat_map(|d| d.extra.iter().cloned()));
    for url in dedupe(chain_urls) {
        if tr.exhausted() {
            break;
        }
        let t = tr.trace(&url, REQUEST_TIMEOUT_MS);
        chained.insert(url.clone());
        facts.chains.push(chain_of(&url, &t));
    }
    for (page, href, media) in alternates {
        // Cached when the chain phase reached it; otherwise traced now, or failed as budget-spent.
        let t = tr.trace(&href, REQUEST_TIMEOUT_MS);
        facts.mobile_alternates.push(MobileAlternateFact {
            page,
            href,
            media,
            status: t.final_status,
            final_url: t.final_url.clone(),
            canonical_back: t.entry.canonical.clone(),
        });
    }

    // Subresources of every crawled page, and the images among them.
    let mut uses_by_url: HashMap<String, Vec<ImageUse>> = HashMap::new();
    for doc in &docs {
        for u in &doc.scan.uses {
            if let Some(abs) = resolve_ref(&doc.base, &u.raw) {
                uses_by_url.entry(abs).or_default().push(ImageUse {
                    page: doc.url.clone(),
                    width_attr: u.width_attr.clone(),
                    height_attr: u.height_attr.clone(),
                    alt: u.alt.clone(),
                    loading: u.loading.clone(),
                    decoding: u.decoding.clone(),
                    fetchpriority: u.fetchpriority.clone(),
                    srcset: u.srcset,
                    sizes: u.sizes,
                    in_picture: u.in_picture,
                    in_figure_with_caption: u.in_figure_with_caption,
                });
            }
        }
    }
    // Queue: page subresources first, then the inline `<style>` references of each page. A probed
    // stylesheet adds its own `@import` and `@font-face` references when it is reached.
    let mut assets = AssetQueue {
        queue: VecDeque::new(),
        seen: HashSet::new(),
        cap: cx.options.max_assets,
    };
    for doc in &docs {
        for sub in &doc.scan.subs {
            if let Some(abs) = resolve_ref(&doc.base, &sub.raw) {
                assets.offer(Pending {
                    page: doc.url.clone(),
                    kind: sub.kind,
                    url: abs,
                    initiator: None,
                    markup: sub.markup.clone(),
                });
            }
        }
        for css_text in &doc.scan.inline_css {
            for (kind, raw) in css::refs(css_text) {
                if let Some(abs) = resolve_ref(&doc.base, &raw) {
                    assets.offer(Pending {
                        page: doc.url.clone(),
                        kind,
                        url: abs,
                        initiator: None,
                        markup: SubMarkup::default(),
                    });
                }
            }
        }
    }
    // Asset probing starts per page: the first asset of a page sets its clock.
    let mut epochs: HashMap<String, Instant> = HashMap::new();
    while let Some(p) = assets.queue.pop_front() {
        if tr.exhausted() {
            break;
        }
        let epoch = *epochs.entry(p.page.clone()).or_insert_with(Instant::now);
        let t = tr.trace(&p.url, REQUEST_TIMEOUT_MS);
        if chained.insert(p.url.clone()) {
            facts.chains.push(chain_of(&p.url, &t));
        }
        let e = Rc::clone(&t.entry);
        if p.kind == "stylesheet" {
            for (kind, abs) in &e.css_refs {
                assets.offer(Pending {
                    page: p.page.clone(),
                    kind: *kind,
                    url: abs.clone(),
                    initiator: Some(p.url.clone()),
                    markup: SubMarkup::default(),
                });
            }
        }
        let (start_ms, duration_ms) = match t.timing {
            Some((start, end)) => (
                Some(signed_ms_between(epoch, start)),
                Some(end.duration_since(start).as_secs_f64() * 1000.0),
            ),
            None => (None, None),
        };
        facts.assets.push(AssetFact {
            page: p.page.clone(),
            kind: p.kind,
            url: p.url.clone(),
            status: t.final_status,
            final_url: t.final_url.clone(),
            hops: t.hops.len(),
            content_type: e.content_type.clone(),
            content_length: e.content_length,
            body_bytes: e.body_bytes,
            content_encoding: e.content_encoding.clone(),
            cache_control: e.cache_control.clone(),
            etag: e.etag,
            last_modified: e.last_modified,
            same_origin: host_of(&p.url) == host,
            start_ms,
            ttfb_ms: e.ttfb_ms.map(|ms| ms as f64),
            duration_ms,
            protocol: e.protocol.clone(),
            headers: e.headers.clone(),
            set_cookie: e.set_cookie.clone(),
            initiator: p.initiator.clone(),
            in_head: p.markup.in_head,
            media: p.markup.media.clone(),
            is_async: p.markup.is_async,
            is_defer: p.markup.is_defer,
            is_module: p.markup.is_module,
            rel: p.markup.rel.clone(),
            as_attr: p.markup.as_attr.clone(),
            fetchpriority: p.markup.fetchpriority.clone(),
            crossorigin: p.markup.crossorigin.clone(),
        });
        if p.kind == "image" || p.kind == "icon" {
            facts.images.push(ImageFact {
                url: p.url.clone(),
                status: t.final_status,
                bytes: e.body_bytes,
                format: e.image.map(|i| i.format),
                natural_width: e.image.and_then(|i| i.width),
                natural_height: e.image.and_then(|i| i.height),
                animated: e.image.and_then(|i| i.animated),
                declared: uses_by_url.get(&p.url).cloned().unwrap_or_default(),
            });
        }
    }

    // Open Graph and Twitter card images.
    'og: for doc in &docs {
        let declared_w =
            meta_value(&doc.scan, "og:image:width").and_then(|v| v.parse::<u32>().ok());
        let declared_h =
            meta_value(&doc.scan, "og:image:height").and_then(|v| v.parse::<u32>().ok());
        let mut first_og = true;
        for (key, content) in &doc.scan.meta {
            if !matches!(
                key.as_str(),
                "og:image"
                    | "og:image:url"
                    | "og:image:secure_url"
                    | "twitter:image"
                    | "twitter:image:src"
            ) {
                continue;
            }
            if tr.exhausted() {
                break 'og;
            }
            let is_first = key == "og:image" && first_og;
            if key == "og:image" {
                first_og = false;
            }
            let Some(url) = resolve_ref(&doc.base, content) else {
                continue;
            };
            let t = tr.trace(&url, REQUEST_TIMEOUT_MS);
            let e = Rc::clone(&t.entry);
            facts.og_images.push(OgImageFact {
                page: doc.url.clone(),
                url,
                status: t.final_status,
                bytes: e.body_bytes,
                natural_width: e.image.and_then(|i| i.width),
                natural_height: e.image.and_then(|i| i.height),
                format: e.image.map(|i| i.format),
                declared_width: if is_first { declared_w } else { None },
                declared_height: if is_first { declared_h } else { None },
            });
        }
    }

    // External links, from the raw anchors of every page.
    let mut ext_order: Vec<String> = Vec::new();
    let mut ext_sources: HashMap<String, Vec<String>> = HashMap::new();
    for (target, page) in &idx.externals {
        if !ext_sources.contains_key(target) {
            ext_order.push(target.clone());
        }
        let sources = ext_sources.entry(target.clone()).or_default();
        if !sources.contains(page) {
            sources.push(page.clone());
        }
    }
    for url in ext_order.into_iter().take(cx.options.max_external_links) {
        if tr.exhausted() {
            break;
        }
        let t = tr.trace(&url, EXTERNAL_TIMEOUT_MS);
        let error = t
            .error
            .clone()
            .or_else(|| t.loop_detected.then(|| "redirect loop".to_string()));
        facts.external.push(ExternalLinkFact {
            url: url.clone(),
            status: t.final_status,
            final_url: t.final_url.clone(),
            hops: t.hops.len(),
            error,
            sources: ext_sources.remove(&url).unwrap_or_default(),
        });
    }

    // Forms: GET actions are requested, nothing is submitted.
    for doc in &docs {
        for form in &doc.scan.forms {
            let resolved = match form.action.as_deref() {
                None => None,
                Some("") => Some(doc.url.clone()),
                Some(a) => resolve_ref(&doc.base, a),
            };
            let action = match (form.action.as_deref(), &resolved) {
                (None, _) => None,
                (_, Some(url)) => Some(url.clone()),
                (Some(raw), None) => Some(raw.to_string()),
            };
            let action_status = match resolved.as_deref() {
                Some(url) if form.method == "get" && url == doc.url => {
                    Some(doc.status).filter(|s| *s != 0)
                }
                Some(url) if form.method == "get" && !tr.exhausted() => {
                    let t = tr.trace(url, REQUEST_TIMEOUT_MS);
                    t.error.is_none().then_some(t.final_status)
                }
                _ => None,
            };
            facts.forms.push(FormFact {
                page: doc.url.clone(),
                action,
                method: form.method.clone(),
                action_status,
                has_password: form.has_password,
                input_names: form.input_names.clone(),
                has_captcha_marker: form.has_captcha_marker,
            });
        }
    }

    // PDF links: size from a 2xx answer.
    for url in &idx.pdf_targets {
        if tr.exhausted() {
            break;
        }
        let t = tr.trace(url, REQUEST_TIMEOUT_MS);
        if t.error.is_none() && (200..300).contains(&t.final_status) {
            let e = &t.entry;
            facts
                .pdfs
                .push((url.clone(), e.content_length.unwrap_or(e.body_bytes)));
        }
    }

    facts.requests_made = tr.requests();
    facts.budget_exhausted = tr.exhausted();
    facts.elapsed_ms = started.elapsed().as_millis() as u64;
    facts
}

/// Read every anchor once: the anchor facts, fragment checks, inbound and click-graph data.
fn index_links(
    docs: &[Doc],
    host: &str,
    doc_index: &HashMap<String, usize>,
    facts: &mut LinkScanFacts,
) -> LinkIndex {
    let mut idx = LinkIndex::default();
    let mut seen_internal: HashSet<String> = HashSet::new();
    let mut seen_pdf: HashSet<String> = HashSet::new();
    for doc in docs {
        for a in &doc.scan.anchors {
            let target = anchor_target(doc, a);
            let is_internal = target.as_deref().is_some_and(|t| host_of(t) == host);
            let target_key = target.as_deref().and_then(normalize);
            facts.anchors.push(AnchorFact {
                page: doc.url.clone(),
                href: a.href.clone(),
                text: a.text.clone(),
                rel: a.rel.clone(),
                target: target.clone(),
                is_internal,
                in_nav: a.in_nav,
                in_footer: a.in_footer,
                in_main: a.in_main,
                has_onclick: a.has_onclick,
                aria_label: a.aria_label.clone(),
                title: a.title.clone(),
                wraps_image_alt: a.wraps_image_alt.clone(),
            });
            let Some(t) = target else {
                continue;
            };
            let fragment = split_fragment(a.href.trim()).1.filter(|f| !f.is_empty());
            if let (Some(fragment), Some(key)) = (fragment, target_key.as_ref()) {
                if let Some(&i) = doc_index.get(key) {
                    let ids = &docs[i].scan.ids;
                    let decoded = percent_decode(fragment);
                    facts.fragments.push(FragmentFact {
                        page: doc.url.clone(),
                        href: a.href.clone(),
                        target_page: key.clone(),
                        fragment: fragment.to_string(),
                        exists: fragment == "top"
                            || ids.contains(fragment)
                            || ids.contains(&decoded),
                    });
                }
            }
            if is_internal {
                let Some(key) = target_key else {
                    continue;
                };
                if seen_internal.insert(key.clone()) {
                    idx.internal_order.push(t.clone());
                }
                idx.internal_keys.insert(key.clone());
                let nofollow = a.rel.iter().any(|r| r == "nofollow");
                let acc = idx.inbound.entry(key.clone()).or_insert_with(|| Acc {
                    all_nav: true,
                    ..Default::default()
                });
                acc.total += 1;
                if nofollow {
                    acc.nofollow += 1;
                } else {
                    acc.followed += 1;
                }
                acc.all_nav &= a.in_nav;
                if !a.text.is_empty()
                    && acc.texts.len() < INBOUND_TEXT_CAP
                    && !acc.texts.contains(&a.text)
                {
                    acc.texts.push(a.text.clone());
                }
                if !nofollow {
                    if let Some(from) = doc.key.as_ref() {
                        idx.edges.entry(from.clone()).or_default().insert(key);
                    }
                }
            } else {
                idx.externals.push((t.clone(), doc.url.clone()));
            }
            let path = t.split('?').next().unwrap_or("");
            if path.to_ascii_lowercase().ends_with(".pdf") && seen_pdf.insert(t.clone()) {
                idx.pdf_targets.push(t);
            }
        }
    }
    idx
}

/// The absolute target of an anchor without its fragment. A fragment-only href targets its page.
fn anchor_target(doc: &Doc, a: &RawAnchor) -> Option<String> {
    let href = a.href.trim();
    if href.is_empty() || href == "#" {
        return None;
    }
    if href.starts_with('#') {
        return Some(strip_fragment(&doc.url).to_string());
    }
    resolve_ref(&doc.base, href)
}

/// Breadth-first depth from the start page over the followed internal links.
fn click_depth(edges: &BTreeMap<String, BTreeSet<String>>, start: &str) -> Vec<(String, u32)> {
    let Some(root) = normalize(start) else {
        return Vec::new();
    };
    let mut depth: BTreeMap<String, u32> = BTreeMap::new();
    depth.insert(root.clone(), 0);
    let mut queue = VecDeque::from([root]);
    while let Some(url) = queue.pop_front() {
        let d = depth.get(&url).copied().unwrap_or(0);
        if let Some(next) = edges.get(&url) {
            for v in next {
                if !depth.contains_key(v) {
                    depth.insert(v.clone(), d + 1);
                    queue.push_back(v.clone());
                }
            }
        }
    }
    let mut out: Vec<(String, u32)> = depth.into_iter().collect();
    out.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    out
}

fn chain_of(start: &str, t: &Trace) -> RedirectChain {
    RedirectChain {
        start: start.to_string(),
        hops: t.hops.clone(),
        final_url: t.final_url.clone(),
        final_status: t.final_status,
        loop_detected: t.loop_detected,
        error: t.error.clone(),
    }
}

/// Milliseconds from `from` to `to`, negative when `to` is earlier.
fn signed_ms_between(from: Instant, to: Instant) -> f64 {
    if to >= from {
        to.duration_since(from).as_secs_f64() * 1000.0
    } else {
        -(from.duration_since(to).as_secs_f64() * 1000.0)
    }
}

fn meta_value<'a>(scan: &'a PageScan, key: &str) -> Option<&'a str> {
    scan.meta
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// Keep the first occurrence of each string.
fn dedupe(urls: Vec<String>) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    urls.into_iter()
        .filter(|u| seen.insert(u.clone()))
        .collect()
}
