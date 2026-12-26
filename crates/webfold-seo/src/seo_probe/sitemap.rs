//! Every sitemap document with its parse status, size, URL count and per-URL lastmod, plus the status of sitemap URLs the crawl did not reach.
//!
//! Contract: this file owns `SitemapFacts` and `collect`. Add fields to `SitemapFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.
//!
//! Discovery: the `Sitemap:` lines of robots.txt, or, when robots.txt names none, the first of
//! `/sitemap.xml`, `/sitemap_index.xml`, `/sitemap-index.xml` that answers 2xx. Sitemap indexes
//! are followed breadth-first. When no news sitemap is among the declared or fallback documents,
//! `/news-sitemap.xml` and `/sitemap-news.xml` are tried, and kept only when one is a news
//! sitemap. Every request goes through `cx.backend`.
//!
//! Parsing lives in `sitemap/xml.rs` (well-formedness and structure) and `sitemap/dates.rs`
//! (W3C and RFC 1123 dates). This file gathers the facts; it does not judge them.

mod dates;
mod xml;

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::io::Read;
use std::time::Instant;

use super::ProbeCx;
use crate::crawl_plan::{host_of, normalize, resolve, Robots};
use crate::fetch::FetchOptions;
use crate::seo::JsonLdBlock;
use crate::seo_audit::CrawledPage;

/// Sitemap documents fetched per audit, including indexes and their children.
pub const MAX_DOCUMENTS: usize = 30;
/// Bytes per document, both as served and after gzip decoding.
pub const MAX_DOCUMENT_BYTES: usize = 10 * 1024 * 1024;
/// Entries kept per document. Counts above this are still reported in `url_count`.
pub const MAX_ENTRIES_PER_DOCUMENT: usize = 50_000;
/// Entries kept across all documents.
pub const MAX_ENTRIES_TOTAL: usize = 100_000;
/// Fallback sitemap locations, tried in order when robots.txt names none.
const FALLBACK_PATHS: [&str; 3] = ["/sitemap.xml", "/sitemap_index.xml", "/sitemap-index.xml"];
/// Conventional news sitemap locations, tried in order when the declared and fallback
/// documents hold no news sitemap. A news sitemap found only here is undeclared.
const NEWS_FALLBACK_PATHS: [&str; 2] = ["/news-sitemap.xml", "/sitemap-news.xml"];
/// The Google News sitemap extension's namespace. A document that declares it presents itself
/// as a news sitemap, whether or not its entries carry the extension (Orca item 782 review).
pub(crate) const NEWS_NAMESPACE: &str = "http://www.google.com/schemas/sitemap-news/0.9";
/// Bytes of a probed page read for analysis. Title, meta and JSON-LD sit near the top.
const PROBE_BODY_CAP: usize = 2 * 1024 * 1024;
const MAX_REDIRECTS: u32 = 5;
const TIMEOUT_MS: u64 = 15_000;

/// Everything the sitemap collector found. Every field is empty, zero or `false` when the
/// fact was not collected, and an audit with no sitemap yields the `Default` value.
#[derive(Debug, Clone, Default)]
pub struct SitemapFacts {
    /// Reserved for a failure that stops collection as a whole. Per-document failures are in
    /// `SitemapDoc::parse_error`. Always `None` in this version.
    pub error: Option<String>,
    /// Every sitemap document fetched, in the order they were visited. Empty when no sitemap
    /// was found.
    pub documents: Vec<SitemapDoc>,
    /// True when any cap was hit: the document cap, an entry cap, or the probe cap. Each
    /// capped `SitemapDoc` also sets its own `truncated`.
    pub truncated: bool,
    /// Status of each distinct listed URL. Crawled URLs are filled from the crawl with no
    /// request. Other URLs get one GET without redirects, up to `max_sitemap_urls`. Listed
    /// URLs past that budget are omitted and set `truncated`.
    pub url_status: Vec<SitemapUrlStatus>,
    /// Normalised URLs listed more than once within a single document.
    pub duplicate_locs: Vec<String>,
    /// `(normalised URL, documents that list it)` for URLs listed by two or more documents.
    pub cross_document_duplicates: Vec<(String, Vec<String>)>,
    /// Listed `loc` values whose host differs from the audited origin's host.
    pub off_host_locs: Vec<String>,
    /// Listed `loc` values that do not use `https://`.
    pub non_https_locs: Vec<String>,
    /// Entries whose page was crawled or probed and whose lastmod is a valid date, compared
    /// with the page's `Last-Modified` header and its JSON-LD `dateModified`. One fact per
    /// source per URL. Empty when no such comparison exists.
    pub lastmod_drift: Vec<LastmodDriftFact>,
    /// Crawled 2xx pages with no noindex, a self or absent canonical, and no sitemap entry.
    /// Empty when no sitemap document parsed, so a missing sitemap does not flag every page.
    pub indexable_not_in_sitemap: Vec<String>,
    /// Listed URLs on the audited host that robots.txt disallows for `*`. Empty without a
    /// robots.txt.
    pub listed_but_disallowed: Vec<String>,
    /// True when robots.txt has at least one `Sitemap:` line.
    pub robots_declares_sitemap: bool,
    /// True when any document has `lastmod_all_identical` set. Empty documents contribute false.
    pub lastmod_all_identical: bool,
    /// Sum of `SitemapDoc::lastmod_missing_count` over every document.
    pub lastmod_missing_count: usize,
    /// HTTP requests this collector made through `cx.backend`, failed ones included.
    pub requests_made: usize,
    /// Wall-clock time of `collect` in milliseconds.
    pub elapsed_ms: u64,
    /// The instant (Unix seconds) date comparisons were made against: `lastmod_in_future`
    /// and the news 48-hour window.
    pub collected_at: i64,
}

/// One sitemap document: a `urlset` or a `sitemapindex`, as fetched and checked.
#[derive(Debug, Clone, Default)]
pub struct SitemapDoc {
    /// URL the document was fetched from.
    pub url: String,
    /// HTTP status of the fetch after redirects. 0 when the request failed.
    pub status: u16,
    /// Size of the response body as served, before any gzip decoding.
    pub bytes: usize,
    /// `Content-Type` header of the response, when present.
    pub content_type: Option<String>,
    /// True when the root element is `sitemapindex`.
    pub is_index: bool,
    /// True when the document is well formed and has a valid `urlset` or `sitemapindex` shape.
    /// When false, `entries` and `child_sitemaps` are empty.
    pub parse_ok: bool,
    /// Why the document failed: a request error, a non-2xx status, a size or gzip problem,
    /// or the first well-formedness or structure error with its line.
    pub parse_error: Option<String>,
    /// Number of `url` entries for a `urlset`, or `sitemap` entries for an index.
    pub url_count: usize,
    /// `loc` of each child sitemap of an index, as written. Empty for a `urlset`.
    pub child_sitemaps: Vec<String>,
    /// True when robots.txt named this document. False for children and for fallback paths.
    pub declared_in_robots: bool,
    /// True when the body was gzip (detected by magic bytes or a `.gz` name).
    pub gzip: bool,
    /// True when the document starts with an `<?xml ... ?>` declaration.
    pub has_xml_declaration: bool,
    /// `xmlns` of the root element, when present.
    pub namespace: Option<String>,
    /// The entries kept from this document, at most `MAX_ENTRIES_PER_DOCUMENT` and within
    /// the total cap. Empty for an index or a failed document.
    pub entries: Vec<SitemapEntryFact>,
    /// True when entries were dropped by a cap.
    pub truncated: bool,
    /// Count of `url` entries with no `lastmod`. Counted over every entry, including ones
    /// dropped by a cap.
    pub lastmod_missing_count: usize,
    /// True when there are at least 5 entries, every one has a valid `lastmod`, and all those
    /// instants (to the second) are equal. False otherwise.
    pub lastmod_all_identical: bool,
    /// True when the document is a news sitemap: the Google News namespace is declared, or
    /// any entry carries a `news:news` element.
    pub is_news: bool,
    /// For a news document: the status of a second request to the document URL that does not
    /// follow redirects. Google News reads the sitemap at its declared address, so a 3xx here
    /// is a defect even when the redirected fetch parsed. `None` when not probed.
    pub direct_status: Option<u16>,
    /// The absolute redirect target of that second request, when it answered 3xx.
    pub direct_location: Option<String>,
    /// True when robots.txt named the sitemap index that led here (one level, no recursion).
    /// A document is discoverable when robots.txt names it directly (`declared_in_robots`)
    /// or through such an index.
    pub declared_via_index: bool,
}

/// The `news:news` extension fields of one entry, when the entry carries the element (the
/// Google News sitemap namespace).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewsEntryFact {
    /// `news:publication/news:name` text, when present.
    pub publication_name: Option<String>,
    /// `news:publication/news:language` text, when present.
    pub publication_language: Option<String>,
    /// `news:publication_date` text, when present.
    pub publication_date: Option<String>,
    /// `news:title` text, when present.
    pub title: Option<String>,
}

/// One `url` entry of a sitemap.
#[derive(Debug, Clone, Default)]
pub struct SitemapEntryFact {
    /// The `loc` as written, trimmed and entity-decoded.
    pub loc: String,
    /// The `lastmod` text as written, `None` when absent or empty.
    pub lastmod: Option<String>,
    /// The `changefreq` text as written, `None` when absent or empty.
    pub changefreq: Option<String>,
    /// The `priority` text as written, `None` when absent or empty.
    pub priority: Option<String>,
    /// The document URL this entry came from.
    pub source_sitemap: String,
    /// `(hreflang, href)` of each `link rel="alternate"` child. Empty when there are none.
    pub hreflang_alternates: Vec<(String, String)>,
    /// Number of `image` children (the image sitemap extension).
    pub image_count: usize,
    /// True when `lastmod` is a W3C datetime with a timezone (or a date alone). False when it
    /// is absent or not a valid W3C datetime.
    pub lastmod_valid: bool,
    /// True when `lastmod_valid` and the instant is later than the time of the audit.
    pub lastmod_in_future: bool,
    /// The entry's `news:news` extension fields, when the entry carries the element.
    pub news: Option<NewsEntryFact>,
    /// The instant the news 48-hour window is judged on, `None` when there is no news element.
    /// `publication_date` when it is written, else `lastmod`: a `publication_date` that is
    /// written but unreadable stays `None` and does not fall back (lenient: a missing timezone
    /// reads as UTC).
    pub news_date_instant: Option<i64>,
}

/// The status of one listed URL, from a crawled page or from a probe request.
#[derive(Debug, Clone, Default)]
pub struct SitemapUrlStatus {
    /// The listed `loc`.
    pub url: String,
    /// HTTP status. For a crawled page this is the final status after redirects. 0 when the
    /// request failed.
    pub status: u16,
    /// The absolute `Location` of a redirect response, from a probe only. `None` for a crawled
    /// page, because the crawl followed redirects and did not keep the first hop.
    pub location: Option<String>,
    /// The canonical URL of the page as written (`link rel=canonical`), when present.
    pub canonical: Option<String>,
    /// The `robots` meta content, when present.
    pub robots_meta: Option<String>,
    /// The `X-Robots-Tag` header, when present.
    pub x_robots_tag: Option<String>,
    /// The non-empty `<title>`, when present.
    pub title: Option<String>,
    /// The `Last-Modified` header, when present.
    pub last_modified_header: Option<String>,
    /// Crawled pages (other than the URL itself) that link to this URL. Counts the links of the
    /// page analysis, which are resolved to absolute URLs, so a link that only appears in raw
    /// HTML is not counted.
    pub inbound_links: usize,
}

/// One comparison between a sitemap `lastmod` and a page's own date.
#[derive(Debug, Clone, Default)]
pub struct LastmodDriftFact {
    /// The listed URL.
    pub url: String,
    /// The `lastmod` text from the sitemap.
    pub sitemap_lastmod: String,
    /// The page's date as written: a `Last-Modified` header value, or a JSON-LD
    /// `dateModified` string.
    pub page_date: String,
    /// `"header"` for `Last-Modified`, `"jsonld"` for `dateModified`.
    pub source: &'static str,
    /// Absolute difference between the two instants, in whole days (rounded down). Always
    /// zero or more; the sign is not kept.
    pub days_apart: u64,
}

/// Where a queued document came from. Only `Robots` and `Index` documents are recorded when
/// they fail; fallback paths are recorded only when they answer 2xx.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Robots,
    Fallback,
    Index,
}

struct Pending {
    url: String,
    origin: Origin,
    /// A response already fetched while probing the fallback paths.
    prefetched: Option<Got>,
    /// True when robots.txt named the index this document was reached through.
    parent_declared: bool,
}

/// A response, or the reason there was none.
#[derive(Clone, Default)]
struct Got {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    error: Option<String>,
}

/// A listed URL, the first entry seen for its normalised form.
struct Listed {
    norm: String,
    loc: String,
    /// `(lastmod text, instant)` when the first entry's lastmod is a valid W3C datetime.
    lastmod: Option<(String, i64)>,
}

/// Counts requests and wraps the backend call. Collection never fails on a request error.
struct Net<'a, 'b> {
    cx: &'a ProbeCx<'b>,
    requests: usize,
}

impl Net<'_, '_> {
    fn get(&mut self, url: &str, follow_redirects: bool) -> Got {
        self.requests += 1;
        let opts = FetchOptions {
            follow_redirects,
            max_redirects: if follow_redirects { MAX_REDIRECTS } else { 0 },
            timeout_ms: TIMEOUT_MS,
            ..Default::default()
        };
        match self.cx.rt.block_on(self.cx.backend.fetch(url, &opts)) {
            Ok(r) => Got {
                status: r.status,
                headers: r.headers,
                body: r.body,
                error: None,
            },
            Err(e) => Got {
                error: Some(e),
                ..Default::default()
            },
        }
    }
}

/// See the module doc. Every field is empty or `None` when the fact was not collected.
pub fn collect(cx: &ProbeCx<'_>, robots_txt: Option<&str>, pages: &[CrawledPage]) -> SitemapFacts {
    let started = Instant::now();
    let mut net = Net { cx, requests: 0 };
    let mut facts = SitemapFacts::default();
    let now = dates::now_secs();
    facts.collected_at = now;
    let origin_host = host_of(cx.origin);

    let declared = robots_txt
        .map(|t| Robots::parse(t).sitemaps)
        .unwrap_or_default();
    facts.robots_declares_sitemap = !declared.is_empty();

    // Discovery, then breadth-first traversal of the documents.
    let robots_url = format!("{}/robots.txt", cx.origin);
    let mut queue: VecDeque<Pending> = VecDeque::new();
    if declared.is_empty() {
        for path in FALLBACK_PATHS {
            let url = format!("{}{path}", cx.origin);
            let got = net.get(&url, true);
            if got.error.is_none() && (200..300).contains(&got.status) {
                queue.push_back(Pending {
                    url,
                    origin: Origin::Fallback,
                    prefetched: Some(got),
                    parent_declared: false,
                });
                break;
            }
        }
    } else {
        for href in &declared {
            if let Some(url) = resolve(&robots_url, href) {
                queue.push_back(Pending {
                    url,
                    origin: Origin::Robots,
                    prefetched: None,
                    parent_declared: false,
                });
            }
        }
    }

    let mut docs: Vec<SitemapDoc> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut entries_total = 0usize;
    while let Some(pending) = queue.pop_front() {
        let key = normalize(&pending.url).unwrap_or_else(|| pending.url.clone());
        if !seen.insert(key) {
            continue;
        }
        if docs.len() >= MAX_DOCUMENTS {
            facts.truncated = true;
            break;
        }
        let got = match pending.prefetched {
            Some(got) => got,
            None => net.get(&pending.url, true),
        };
        let budget = MAX_ENTRIES_TOTAL.saturating_sub(entries_total);
        let mut doc = build_doc(
            &pending.url,
            &got,
            pending.origin == Origin::Robots,
            now,
            budget,
        );
        entries_total += doc.entries.len();
        if doc.truncated {
            facts.truncated = true;
        }
        doc.declared_via_index = pending.parent_declared;
        // A news sitemap must answer 200 at its declared address: ask again without
        // following redirects, so a redirect that the traversal followed is still seen.
        if doc.parse_ok && doc.is_news {
            let direct = net.get(&doc.url, false);
            doc.direct_status = Some(direct.status);
            if (300..400).contains(&direct.status) {
                doc.direct_location = header(&direct.headers, "location")
                    .map(|value| resolve(&doc.url, &value).unwrap_or(value));
            }
        }
        for child in &doc.child_sitemaps {
            if let Some(url) = resolve(&pending.url, child) {
                queue.push_back(Pending {
                    url,
                    origin: Origin::Index,
                    prefetched: None,
                    parent_declared: pending.origin == Origin::Robots,
                });
            }
        }
        docs.push(doc);
    }

    // A news sitemap nobody declares is found late, if at all: look at the conventional
    // paths when no news document was declared or reached.
    if !docs.iter().any(|d| d.is_news) {
        for path in NEWS_FALLBACK_PATHS {
            let url = format!("{}{path}", cx.origin);
            let key = normalize(&url).unwrap_or_else(|| url.clone());
            if seen.contains(&key) {
                continue;
            }
            seen.insert(key);
            let got = net.get(&url, true);
            if got.error.is_some() || !(200..300).contains(&got.status) {
                continue;
            }
            let budget = MAX_ENTRIES_TOTAL.saturating_sub(entries_total);
            let mut doc = build_doc(&url, &got, false, now, budget);
            // Only a news sitemap counts here: a soft 404 or a plain urlset at one of these
            // paths is not a sitemap finding, so it is dropped rather than recorded.
            if !doc.parse_ok || !doc.is_news {
                continue;
            }
            if doc.truncated {
                facts.truncated = true;
            }
            let direct = net.get(&doc.url, false);
            doc.direct_status = Some(direct.status);
            if (300..400).contains(&direct.status) {
                doc.direct_location = header(&direct.headers, "location")
                    .map(|value| resolve(&doc.url, &value).unwrap_or(value));
            }
            docs.push(doc);
            break;
        }
    }
    facts.documents = docs;

    // Cross-document facts over the documents that parsed.
    let mut dup_within: BTreeSet<String> = BTreeSet::new();
    let mut by_url: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut off_host: BTreeSet<String> = BTreeSet::new();
    let mut non_https: BTreeSet<String> = BTreeSet::new();
    for doc in facts.documents.iter().filter(|d| d.parse_ok) {
        let mut here: BTreeSet<String> = BTreeSet::new();
        for entry in &doc.entries {
            let norm = normalize(&entry.loc).unwrap_or_else(|| entry.loc.clone());
            if !here.insert(norm.clone()) {
                dup_within.insert(norm.clone());
            }
            by_url.entry(norm).or_default().insert(doc.url.clone());
            if host_of(&entry.loc) != origin_host {
                off_host.insert(entry.loc.clone());
            }
            if !entry.loc.to_ascii_lowercase().starts_with("https://") {
                non_https.insert(entry.loc.clone());
            }
        }
    }
    facts.duplicate_locs = dup_within.into_iter().collect();
    facts.cross_document_duplicates = by_url
        .into_iter()
        .filter(|(_, docs)| docs.len() >= 2)
        .map(|(url, docs)| (url, docs.into_iter().collect()))
        .collect();
    facts.off_host_locs = off_host.into_iter().collect();
    facts.non_https_locs = non_https.into_iter().collect();

    // Distinct listed URLs, in document order.
    let mut listed: Vec<Listed> = Vec::new();
    let mut listed_seen: HashSet<String> = HashSet::new();
    for doc in facts.documents.iter().filter(|d| d.parse_ok) {
        for entry in &doc.entries {
            let Some(norm) = normalize(&entry.loc) else {
                continue;
            };
            if !listed_seen.insert(norm.clone()) {
                continue;
            }
            let lastmod = entry
                .lastmod
                .as_deref()
                .and_then(|text| dates::parse_w3c(text, true).map(|secs| (text.to_string(), secs)));
            listed.push(Listed {
                norm,
                loc: entry.loc.clone(),
                lastmod,
            });
        }
    }

    // Inbound links from the crawl, keyed by normalised target.
    let mut inbound: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut page_by_norm: BTreeMap<String, &CrawledPage> = BTreeMap::new();
    for page in pages {
        let Some(page_norm) = normalize(&page.url) else {
            continue;
        };
        page_by_norm.entry(page_norm.clone()).or_insert(page);
        for link in &page.analysis.links {
            let Some(target) = resolve(&page.url, &link.href).and_then(|u| normalize(&u)) else {
                continue;
            };
            if target != page_norm {
                inbound.entry(target).or_default().insert(page_norm.clone());
            }
        }
    }

    // Status of each listed URL, and lastmod drift for the ones with a page.
    let mut probes_left = cx.options.max_sitemap_urls;
    for item in &listed {
        let inbound_links = inbound.get(&item.norm).map_or(0, BTreeSet::len);
        if let Some(page) = page_by_norm.get(&item.norm) {
            let last_modified = header(&page.headers, "last-modified");
            facts.url_status.push(SitemapUrlStatus {
                url: item.loc.clone(),
                status: page.status,
                location: None,
                canonical: page.analysis.canonical.clone(),
                robots_meta: page.analysis.robots.clone(),
                x_robots_tag: header(&page.headers, "x-robots-tag"),
                title: non_empty(&page.analysis.title),
                last_modified_header: last_modified.clone(),
                inbound_links,
            });
            if let Some(lastmod) = &item.lastmod {
                drift_facts(
                    &item.loc,
                    lastmod,
                    last_modified.as_deref(),
                    &page.analysis.json_ld,
                    &mut facts.lastmod_drift,
                );
            }
        } else if probes_left > 0 {
            probes_left -= 1;
            let got = net.get(&item.loc, false);
            let location = header(&got.headers, "location")
                .map(|value| resolve(&item.loc, &value).unwrap_or(value));
            let html_like = header(&got.headers, "content-type")
                .is_none_or(|ct| ct.to_ascii_lowercase().contains("html"));
            let analysis = if (200..300).contains(&got.status) && got.error.is_none() && html_like {
                let end = got.body.len().min(PROBE_BODY_CAP);
                let html = String::from_utf8_lossy(&got.body[..end]);
                Some(crate::seo::analyze(&item.loc, &item.loc, "", &html))
            } else {
                None
            };
            let last_modified = header(&got.headers, "last-modified");
            facts.url_status.push(SitemapUrlStatus {
                url: item.loc.clone(),
                status: got.status,
                location,
                canonical: analysis.as_ref().and_then(|a| a.canonical.clone()),
                robots_meta: analysis.as_ref().and_then(|a| a.robots.clone()),
                x_robots_tag: header(&got.headers, "x-robots-tag"),
                title: analysis.as_ref().and_then(|a| non_empty(&a.title)),
                last_modified_header: last_modified.clone(),
                inbound_links,
            });
            if let (Some(lastmod), Some(analysis)) = (&item.lastmod, &analysis) {
                drift_facts(
                    &item.loc,
                    lastmod,
                    last_modified.as_deref(),
                    &analysis.json_ld,
                    &mut facts.lastmod_drift,
                );
            }
        } else {
            facts.truncated = true;
        }
    }

    // Coverage against the crawl.
    if facts.documents.iter().any(|d| d.parse_ok) {
        let listed_norms: HashSet<&str> = listed.iter().map(|l| l.norm.as_str()).collect();
        let mut reported: BTreeSet<String> = BTreeSet::new();
        for page in pages.iter().filter(|p| (200..300).contains(&p.status)) {
            let Some(page_norm) = normalize(&page.url) else {
                continue;
            };
            let x_robots = header(&page.headers, "x-robots-tag");
            if is_noindex(page.analysis.robots.as_deref(), x_robots.as_deref()) {
                continue;
            }
            let canonical_is_self =
                match non_empty(page.analysis.canonical.as_deref().unwrap_or("")) {
                    None => true,
                    Some(canonical) => resolve(&page.url, &canonical)
                        .and_then(|u| normalize(&u))
                        .is_some_and(|c| c == page_norm),
                };
            if !canonical_is_self || listed_norms.contains(page_norm.as_str()) {
                continue;
            }
            if reported.insert(page_norm) {
                facts.indexable_not_in_sitemap.push(page.url.clone());
            }
        }
    }
    if let Some(text) = robots_txt {
        let rules = Robots::parse_for(text, "*");
        for item in &listed {
            if host_of(&item.loc) == origin_host && !rules.allows(&path_and_query(&item.loc)) {
                facts.listed_but_disallowed.push(item.loc.clone());
            }
        }
    }

    facts.lastmod_all_identical = facts.documents.iter().any(|d| d.lastmod_all_identical);
    facts.lastmod_missing_count = facts
        .documents
        .iter()
        .map(|d| d.lastmod_missing_count)
        .sum();
    facts.requests_made = net.requests;
    facts.elapsed_ms = started.elapsed().as_millis() as u64;
    facts
}

/// Build the record for one fetched document: decode, parse, and keep up to the entry caps.
fn build_doc(url: &str, got: &Got, declared: bool, now: i64, budget: usize) -> SitemapDoc {
    let mut doc = SitemapDoc {
        url: url.to_string(),
        status: got.status,
        bytes: got.body.len(),
        content_type: header(&got.headers, "content-type"),
        declared_in_robots: declared,
        ..Default::default()
    };
    if let Some(err) = &got.error {
        doc.parse_error = Some(format!("request failed: {err}"));
        return doc;
    }
    if !(200..300).contains(&got.status) {
        doc.parse_error = Some(format!("HTTP {}", got.status));
        return doc;
    }
    if got.body.len() > MAX_DOCUMENT_BYTES {
        doc.parse_error = Some("document is larger than 10 MiB".into());
        return doc;
    }
    let (gzip, decoded) = unwrap_gzip(&got.body);
    doc.gzip = gzip;
    let data = match decoded {
        Ok(data) => data,
        Err(e) => {
            doc.parse_error = Some(e);
            return doc;
        }
    };
    let Ok(text) = std::str::from_utf8(&data) else {
        doc.parse_error = Some("document is not valid UTF-8".into());
        return doc;
    };
    let parsed = match xml::parse(text) {
        Ok(parsed) => parsed,
        Err(e) => {
            doc.parse_error = Some(e);
            return doc;
        }
    };
    doc.parse_ok = true;
    doc.is_index = parsed.is_index;
    doc.has_xml_declaration = parsed.has_xml_declaration;
    doc.namespace = parsed.namespace.clone();
    doc.url_count = parsed.urls.len() + parsed.children.len();
    doc.is_news = parsed
        .namespaces
        .iter()
        .any(|(_, uri)| uri == NEWS_NAMESPACE)
        || parsed.urls.iter().any(|u| u.news.is_some());

    let instants: Vec<Option<i64>> = parsed
        .urls
        .iter()
        .map(|u| u.lastmod.as_deref().and_then(|t| dates::parse_w3c(t, true)))
        .collect();
    doc.lastmod_missing_count = parsed.urls.iter().filter(|u| u.lastmod.is_none()).count();
    doc.lastmod_all_identical = instants.len() >= 5
        && instants.iter().all(Option::is_some)
        && instants
            .first()
            .is_some_and(|first| instants.iter().all(|i| i == first));

    let room = MAX_ENTRIES_PER_DOCUMENT.min(budget);
    if parsed.urls.len() > room {
        doc.truncated = true;
    }
    for (url_entry, instant) in parsed.urls.iter().zip(instants.iter()).take(room) {
        let news = url_entry.news.as_ref().map(|n| NewsEntryFact {
            publication_name: n.publication_name.clone(),
            publication_language: n.publication_language.clone(),
            publication_date: n.publication_date.clone(),
            title: n.title.clone(),
        });
        // The window is judged on publication_date when it is written (unreadable stays
        // None), else on lastmod.
        let news_date_instant = news
            .as_ref()
            .and_then(|n| match n.publication_date.as_deref() {
                Some(text) => dates::parse_w3c(text, false),
                None => url_entry
                    .lastmod
                    .as_deref()
                    .and_then(|t| dates::parse_w3c(t, false)),
            });
        doc.entries.push(SitemapEntryFact {
            loc: url_entry.loc.clone(),
            lastmod: url_entry.lastmod.clone(),
            changefreq: url_entry.changefreq.clone(),
            priority: url_entry.priority.clone(),
            source_sitemap: url.to_string(),
            hreflang_alternates: url_entry.hreflang.clone(),
            image_count: url_entry.image_count,
            lastmod_valid: instant.is_some(),
            lastmod_in_future: instant.is_some_and(|secs| secs > now),
            news,
            news_date_instant,
        });
    }
    doc.child_sitemaps = parsed.children;
    doc
}

/// Decode a gzip body (detected by magic bytes), bounded to the document size limit. Returns
/// whether the body was gzip, and the bytes to parse or the reason they cannot be read.
fn unwrap_gzip(body: &[u8]) -> (bool, Result<Vec<u8>, String>) {
    // A plain body is parsed as it is, even at a `.gz` URL: the backend may already have
    // decoded a `Content-Encoding: gzip` response.
    if !body.starts_with(&[0x1f, 0x8b]) {
        return (false, Ok(body.to_vec()));
    }
    let mut out = Vec::new();
    let limit = MAX_DOCUMENT_BYTES as u64 + 1;
    let decoder = flate2::read::GzDecoder::new(body);
    match decoder.take(limit).read_to_end(&mut out) {
        Err(e) => (true, Err(format!("gzip decode failed: {e}"))),
        Ok(_) if out.len() > MAX_DOCUMENT_BYTES => (
            true,
            Err("decompressed document is larger than 10 MiB".into()),
        ),
        Ok(_) => (true, Ok(out)),
    }
}

/// Compare a sitemap lastmod with the page's `Last-Modified` header and JSON-LD `dateModified`.
fn drift_facts(
    url: &str,
    lastmod: &(String, i64),
    last_modified: Option<&str>,
    json_ld: &[JsonLdBlock],
    out: &mut Vec<LastmodDriftFact>,
) {
    let (text, sitemap_secs) = lastmod;
    if let Some(header_value) = last_modified {
        if let Some(page_secs) = dates::parse_rfc1123(header_value) {
            out.push(LastmodDriftFact {
                url: url.to_string(),
                sitemap_lastmod: text.clone(),
                page_date: header_value.to_string(),
                source: "header",
                days_apart: days_between(*sitemap_secs, page_secs),
            });
        }
    }
    let date_modified = json_ld
        .iter()
        .find_map(|block| dates::json_ld_date_modified(&block.raw));
    if let Some(date) = date_modified {
        if let Some(page_secs) = dates::parse_w3c(&date, false) {
            out.push(LastmodDriftFact {
                url: url.to_string(),
                sitemap_lastmod: text.clone(),
                page_date: date,
                source: "jsonld",
                days_apart: days_between(*sitemap_secs, page_secs),
            });
        }
    }
}

fn days_between(a: i64, b: i64) -> u64 {
    (a - b).unsigned_abs() / 86_400
}

/// Whether a robots meta or `X-Robots-Tag` value contains `noindex`.
fn is_noindex(robots_meta: Option<&str>, x_robots_tag: Option<&str>) -> bool {
    [robots_meta, x_robots_tag]
        .iter()
        .flatten()
        .any(|v| v.to_ascii_lowercase().contains("noindex"))
}

/// The path and query of an absolute URL, with a leading `/`.
fn path_and_query(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    match rest.find(['/', '?']) {
        Some(i) if rest[i..].starts_with('/') => rest[i..].to_string(),
        Some(i) => format!("/{}", &rest[i..]),
        None => "/".to_string(),
    }
}

/// Value of a header, matched without regard to case, trimmed.
fn header(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim().to_string())
}

fn non_empty(text: &str) -> Option<String> {
    let t = text.trim();
    (!t.is_empty()).then(|| t.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::{FetchBackend, FetchResponse};
    use crate::seo::{Link, SeoAnalysis};
    use crate::seo_probe::AuditOptions;
    use std::collections::HashMap;
    use std::future::Future;
    use std::io::Write;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type Route = (u16, Vec<(String, String)>, Vec<u8>);

    /// In-memory backend. Unknown URLs answer 404. Redirects are followed only when asked.
    #[derive(Default)]
    struct Mock {
        routes: HashMap<String, Route>,
        requests: AtomicUsize,
    }

    impl Mock {
        fn route(
            mut self,
            url: impl Into<String>,
            status: u16,
            headers: &[(&str, &str)],
            body: impl Into<Vec<u8>>,
        ) -> Self {
            let headers = headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            self.routes
                .insert(url.into(), (status, headers, body.into()));
            self
        }
    }

    impl FetchBackend for Mock {
        fn fetch<'a>(
            &'a self,
            url: &'a str,
            options: &'a FetchOptions,
        ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
            Box::pin(async move {
                self.requests.fetch_add(1, Ordering::SeqCst);
                let mut current = url.to_string();
                for _ in 0..=10 {
                    let (status, headers, body) = self.routes.get(&current).cloned().unwrap_or((
                        404,
                        Vec::new(),
                        b"not found".to_vec(),
                    ));
                    let location = headers
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case("location"))
                        .map(|(_, v)| v.clone());
                    match location {
                        Some(loc) if options.follow_redirects && (300..400).contains(&status) => {
                            current = resolve(&current, &loc).unwrap_or(loc);
                        }
                        _ => {
                            return Ok(FetchResponse {
                                status,
                                headers,
                                body,
                            })
                        }
                    }
                }
                Err("too many redirects".to_string())
            })
        }
    }

    fn run(
        mock: &Mock,
        options: AuditOptions,
        robots: Option<&str>,
        pages: &[CrawledPage],
    ) -> SitemapFacts {
        let rt = tokio::runtime::Runtime::new().expect("runtime");
        let cx = ProbeCx {
            max_pages: 50,
            rt: rt.handle(),
            backend: mock,
            start: "https://ex.test/",
            origin: "https://ex.test",
            options: &options,
        };
        collect(&cx, robots, pages)
    }

    fn opts() -> AuditOptions {
        AuditOptions::offline()
    }

    fn urlset(locs: &[&str]) -> String {
        let mut s = String::from("<?xml version=\"1.0\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">");
        for loc in locs {
            s.push_str(&format!("<url><loc>{loc}</loc></url>"));
        }
        s.push_str("</urlset>");
        s
    }

    fn page(url: &str, status: u16) -> CrawledPage {
        CrawledPage {
            url: url.into(),
            status,
            analysis: SeoAnalysis {
                url: url.into(),
                resolved_url: url.into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn doc<'f>(facts: &'f SitemapFacts, url: &str) -> &'f SitemapDoc {
        facts
            .documents
            .iter()
            .find(|d| d.url == url)
            .unwrap_or_else(|| panic!("no document {url}"))
    }

    #[test]
    fn sitemap_index_with_two_children() {
        let mock = Mock::default()
            .route(
                "https://ex.test/sitemap_index.xml",
                200,
                &[],
                "<sitemapindex><sitemap><loc>https://ex.test/a.xml</loc></sitemap><sitemap><loc>https://ex.test/b.xml</loc></sitemap></sitemapindex>",
            )
            .route("https://ex.test/a.xml", 200, &[], urlset(&["https://ex.test/one", "https://ex.test/two"]))
            .route("https://ex.test/b.xml", 200, &[], urlset(&["https://ex.test/three"]));
        let robots = "User-agent: *\nSitemap: https://ex.test/sitemap_index.xml\n";
        let facts = run(&mock, opts(), Some(robots), &[]);

        assert!(facts.robots_declares_sitemap);
        assert_eq!(facts.documents.len(), 3);
        let index = &facts.documents[0];
        assert!(index.is_index && index.parse_ok && index.declared_in_robots);
        assert_eq!(index.child_sitemaps.len(), 2);
        assert_eq!(index.url_count, 2);
        let child = doc(&facts, "https://ex.test/a.xml");
        assert!(child.parse_ok && !child.declared_in_robots);
        assert_eq!(child.entries.len(), 2);
        assert_eq!(child.entries[0].source_sitemap, "https://ex.test/a.xml");
        assert_eq!(facts.url_status.len(), 3);
        // one index, two children, three probes of the listed URLs (all 404), and the two
        // conventional news paths (no news document was declared)
        assert_eq!(facts.requests_made, 6 + NEWS_FALLBACK_PATHS.len());
        assert_eq!(
            mock.requests.load(Ordering::SeqCst),
            6 + NEWS_FALLBACK_PATHS.len()
        );
    }

    #[test]
    fn malformed_documents_report_why() {
        let mock = Mock::default()
            .route(
                "https://ex.test/bad.xml",
                200,
                &[],
                "<urlset><url><loc>https://ex.test/a</loc></url>",
            )
            .route(
                "https://ex.test/amp.xml",
                200,
                &[],
                "<urlset><url><loc>https://ex.test/?a=1&b=2</loc></url></urlset>",
            );
        let robots = "Sitemap: https://ex.test/bad.xml\nSitemap: https://ex.test/amp.xml\n";
        let facts = run(&mock, opts(), Some(robots), &[]);

        let bad = doc(&facts, "https://ex.test/bad.xml");
        assert!(!bad.parse_ok);
        assert!(bad
            .parse_error
            .as_deref()
            .is_some_and(|e| e.contains("unclosed")));
        assert!(bad.entries.is_empty());
        let amp = doc(&facts, "https://ex.test/amp.xml");
        assert!(!amp.parse_ok);
        assert!(amp
            .parse_error
            .as_deref()
            .is_some_and(|e| e.contains("unescaped '&'")));
    }

    #[test]
    fn duplicates_within_and_across_documents() {
        let mock = Mock::default()
            .route(
                "https://ex.test/d1.xml",
                200,
                &[],
                urlset(&[
                    "https://ex.test/x",
                    "https://ex.test/x/",
                    "https://ex.test/shared",
                ]),
            )
            .route(
                "https://ex.test/d2.xml",
                200,
                &[],
                urlset(&["https://ex.test/shared", "https://ex.test/y"]),
            );
        let robots = "Sitemap: https://ex.test/d1.xml\nSitemap: https://ex.test/d2.xml\n";
        let facts = run(&mock, opts(), Some(robots), &[]);

        assert_eq!(facts.duplicate_locs, vec!["https://ex.test/x".to_string()]);
        assert_eq!(facts.cross_document_duplicates.len(), 1);
        let (url, docs) = &facts.cross_document_duplicates[0];
        assert_eq!(url, "https://ex.test/shared");
        assert_eq!(
            docs,
            &vec![
                "https://ex.test/d1.xml".to_string(),
                "https://ex.test/d2.xml".to_string()
            ]
        );
    }

    #[test]
    fn off_host_and_non_https_locs() {
        let mock = Mock::default().route(
            "https://ex.test/o.xml",
            200,
            &[],
            urlset(&[
                "https://other.test/p",
                "http://ex.test/h",
                "https://ex.test/ok",
            ]),
        );
        let facts = run(&mock, opts(), Some("Sitemap: https://ex.test/o.xml\n"), &[]);
        assert_eq!(
            facts.off_host_locs,
            vec!["https://other.test/p".to_string()]
        );
        assert_eq!(facts.non_https_locs, vec!["http://ex.test/h".to_string()]);
    }

    #[test]
    fn lastmod_future_invalid_missing_and_identical() {
        let mixed = "<urlset>\
            <url><loc>https://ex.test/future</loc><lastmod>2999-01-01T00:00:00Z</lastmod></url>\
            <url><loc>https://ex.test/bad</loc><lastmod>2020-13-45</lastmod></url>\
            <url><loc>https://ex.test/nolm</loc></url>\
            </urlset>";
        let same: Vec<String> = (1..=6)
            .map(|i| format!("<url><loc>https://ex.test/s{i}</loc><lastmod>2024-05-01T10:00:00Z</lastmod></url>"))
            .collect();
        let same = format!("<urlset>{}</urlset>", same.concat());
        let mock = Mock::default()
            .route("https://ex.test/mixed.xml", 200, &[], mixed)
            .route("https://ex.test/same.xml", 200, &[], same);
        let robots = "Sitemap: https://ex.test/mixed.xml\nSitemap: https://ex.test/same.xml\n";
        let facts = run(&mock, opts(), Some(robots), &[]);

        let mixed = doc(&facts, "https://ex.test/mixed.xml");
        let future = mixed
            .entries
            .iter()
            .find(|e| e.loc.ends_with("/future"))
            .expect("future");
        assert!(future.lastmod_valid && future.lastmod_in_future);
        let bad = mixed
            .entries
            .iter()
            .find(|e| e.loc.ends_with("/bad"))
            .expect("bad");
        assert!(!bad.lastmod_valid && !bad.lastmod_in_future);
        assert_eq!(bad.lastmod.as_deref(), Some("2020-13-45"));
        let nolm = mixed
            .entries
            .iter()
            .find(|e| e.loc.ends_with("/nolm"))
            .expect("nolm");
        assert!(nolm.lastmod.is_none() && !nolm.lastmod_valid);
        assert_eq!(mixed.lastmod_missing_count, 1);
        assert!(!mixed.lastmod_all_identical);
        let same = doc(&facts, "https://ex.test/same.xml");
        assert!(same.lastmod_all_identical);
        assert_eq!(same.lastmod_missing_count, 0);
    }

    #[test]
    fn listed_url_statuses_inbound_links_and_coverage() {
        let mut home = page("https://ex.test/", 200);
        home.analysis.links = vec![Link {
            href: "https://ex.test/linked".into(),
            text: "linked".into(),
            internal: true,
        }];
        let mut linked = page("https://ex.test/linked", 200);
        linked.analysis.robots = Some("noindex, follow".into());
        linked.analysis.canonical = Some("https://ex.test/other".into());
        let mut hidden = page("https://ex.test/hidden", 200);
        hidden.analysis.robots = Some("noindex".into());
        let extra = page("https://ex.test/extra", 200);
        let pages = vec![home, linked, hidden, extra];

        let mock = Mock::default()
            .route(
                "https://ex.test/u.xml",
                200,
                &[],
                urlset(&[
                    "https://ex.test/",
                    "https://ex.test/linked",
                    "https://ex.test/gone",
                    "https://ex.test/moved",
                    "https://ex.test/isolated",
                    "https://ex.test/private/x",
                ]),
            )
            .route("https://ex.test/moved", 301, &[("Location", "/new")], "")
            .route(
                "https://ex.test/isolated",
                200,
                &[],
                "<html><head><title>Isolated page</title></head><body></body></html>",
            );
        let robots = "User-agent: *\nDisallow: /private\nSitemap: https://ex.test/u.xml\n";
        let facts = run(&mock, opts(), Some(robots), &pages);

        let status = |suffix: &str| {
            facts
                .url_status
                .iter()
                .find(|s| s.url.ends_with(suffix))
                .unwrap_or_else(|| panic!("no status for {suffix}"))
        };
        assert_eq!(status("/gone").status, 404);
        let moved = status("/moved");
        assert_eq!(moved.status, 301);
        assert_eq!(moved.location.as_deref(), Some("https://ex.test/new"));
        let isolated = status("/isolated");
        assert_eq!(isolated.status, 200);
        assert_eq!(isolated.inbound_links, 0);
        assert_eq!(isolated.title.as_deref(), Some("Isolated page"));
        assert_eq!(status("/linked").inbound_links, 1);
        assert_eq!(
            status("/linked").robots_meta.as_deref(),
            Some("noindex, follow")
        );
        assert_eq!(status("/").inbound_links, 0);
        assert_eq!(status("/").location, None);

        assert_eq!(
            facts.indexable_not_in_sitemap,
            vec!["https://ex.test/extra".to_string()]
        );
        assert_eq!(
            facts.listed_but_disallowed,
            vec!["https://ex.test/private/x".to_string()]
        );
        // the sitemap, probes of gone, moved, isolated and private/x (the rest are crawled),
        // and the two conventional news paths
        assert_eq!(facts.requests_made, 5 + NEWS_FALLBACK_PATHS.len());
    }

    #[test]
    fn lastmod_drift_from_header_and_json_ld() {
        let mut dated = page("https://ex.test/dated", 200);
        dated.headers = vec![(
            "Last-Modified".into(),
            "Tue, 02 Jan 2024 00:00:00 GMT".into(),
        )];
        dated.analysis.json_ld = vec![JsonLdBlock {
            type_name: "Article".into(),
            raw: r#"{"@type":"Article","dateModified":"2024-01-11"}"#.into(),
        }];
        let mock = Mock::default()
            .route(
                "https://ex.test/dr.xml",
                200,
                &[],
                "<urlset><url><loc>https://ex.test/dated</loc><lastmod>2024-01-01T00:00:00Z</lastmod></url>\
                 <url><loc>https://ex.test/probed</loc><lastmod>2024-01-01T00:00:00Z</lastmod></url></urlset>",
            )
            .route(
                "https://ex.test/probed",
                200,
                &[("Last-Modified", "Mon, 01 Jan 2024 00:00:00 GMT")],
                "<html><head><title>P</title></head></html>",
            );
        let facts = run(
            &mock,
            opts(),
            Some("Sitemap: https://ex.test/dr.xml\n"),
            &[dated],
        );

        let header_dated = facts
            .lastmod_drift
            .iter()
            .find(|d| d.url.ends_with("/dated") && d.source == "header")
            .expect("header drift");
        assert_eq!(header_dated.days_apart, 1);
        assert_eq!(header_dated.sitemap_lastmod, "2024-01-01T00:00:00Z");
        let json_dated = facts
            .lastmod_drift
            .iter()
            .find(|d| d.url.ends_with("/dated") && d.source == "jsonld")
            .expect("jsonld drift");
        assert_eq!(json_dated.days_apart, 10);
        assert_eq!(json_dated.page_date, "2024-01-11");
        let probed = facts
            .lastmod_drift
            .iter()
            .find(|d| d.url.ends_with("/probed"))
            .expect("probed drift");
        assert_eq!(probed.days_apart, 0);
        assert_eq!(probed.source, "header");
    }

    #[test]
    fn document_and_url_caps_hold() {
        // an index with 40 children: only 30 documents are recorded
        let index: String = format!(
            "<sitemapindex>{}</sitemapindex>",
            (0..40)
                .map(|i| format!("<sitemap><loc>https://ex.test/c{i}.xml</loc></sitemap>"))
                .collect::<String>()
        );
        let mut mock = Mock::default().route("https://ex.test/idx.xml", 200, &[], index);
        for i in 0..40 {
            let loc = format!("https://ex.test/p{i}");
            mock = mock.route(
                format!("https://ex.test/c{i}.xml"),
                200,
                &[],
                urlset(&[loc.as_str()]),
            );
        }
        let facts = run(
            &mock,
            opts(),
            Some("Sitemap: https://ex.test/idx.xml\n"),
            &[],
        );
        assert_eq!(facts.documents.len(), MAX_DOCUMENTS);
        assert!(facts.truncated);

        // the probe budget: only two of five unknown listed URLs are requested
        let five: Vec<String> = (0..5).map(|i| format!("https://ex.test/q{i}")).collect();
        let refs: Vec<&str> = five.iter().map(String::as_str).collect();
        let mock = Mock::default().route("https://ex.test/five.xml", 200, &[], urlset(&refs));
        let limited = AuditOptions {
            max_sitemap_urls: 2,
            ..opts()
        };
        let facts = run(
            &mock,
            limited,
            Some("Sitemap: https://ex.test/five.xml\n"),
            &[],
        );
        assert_eq!(facts.url_status.len(), 2);
        assert!(facts.truncated);
        assert_eq!(facts.requests_made, 3 + NEWS_FALLBACK_PATHS.len());
    }

    #[test]
    fn entry_cap_per_document() {
        let body: String = std::iter::once("<urlset>".to_string())
            .chain(
                (0..MAX_ENTRIES_PER_DOCUMENT + 5)
                    .map(|i| format!("<url><loc>https://ex.test/p{i}</loc></url>")),
            )
            .chain(std::iter::once("</urlset>".to_string()))
            .collect();
        let mock = Mock::default().route("https://ex.test/big.xml", 200, &[], body);
        let no_probes = AuditOptions {
            max_sitemap_urls: 0,
            ..opts()
        };
        let facts = run(
            &mock,
            no_probes,
            Some("Sitemap: https://ex.test/big.xml\n"),
            &[],
        );
        let big = doc(&facts, "https://ex.test/big.xml");
        assert_eq!(big.url_count, MAX_ENTRIES_PER_DOCUMENT + 5);
        assert_eq!(big.entries.len(), MAX_ENTRIES_PER_DOCUMENT);
        assert!(big.truncated && facts.truncated);
    }

    #[test]
    fn total_entry_cap_across_documents() {
        let body_of = |name: &str, from: usize, n: usize| {
            let body: String = std::iter::once("<urlset>".to_string())
                .chain(
                    (from..from + n)
                        .map(|i| format!("<url><loc>https://ex.test/{name}{i}</loc></url>")),
                )
                .chain(std::iter::once("</urlset>".to_string()))
                .collect();
            body
        };
        let mock = Mock::default()
            .route("https://ex.test/t1.xml", 200, &[], body_of("a", 0, 40_000))
            .route("https://ex.test/t2.xml", 200, &[], body_of("b", 0, 40_000))
            .route("https://ex.test/t3.xml", 200, &[], body_of("c", 0, 40_000));
        let no_probes = AuditOptions {
            max_sitemap_urls: 0,
            ..opts()
        };
        let robots = "Sitemap: https://ex.test/t1.xml\nSitemap: https://ex.test/t2.xml\nSitemap: https://ex.test/t3.xml\n";
        let facts = run(&mock, no_probes, Some(robots), &[]);
        let kept: usize = facts.documents.iter().map(|d| d.entries.len()).sum();
        assert_eq!(kept, MAX_ENTRIES_TOTAL);
        let third = doc(&facts, "https://ex.test/t3.xml");
        assert_eq!(third.entries.len(), 20_000);
        assert_eq!(third.url_count, 40_000);
        assert!(third.truncated && facts.truncated);
    }

    #[test]
    fn plain_body_at_a_gz_url_is_parsed() {
        let mock = Mock::default().route(
            "https://ex.test/plain.xml.gz",
            200,
            &[],
            urlset(&["https://ex.test/decoded"]),
        );
        let facts = run(
            &mock,
            opts(),
            Some("Sitemap: https://ex.test/plain.xml.gz\n"),
            &[],
        );
        let d = doc(&facts, "https://ex.test/plain.xml.gz");
        assert!(d.parse_ok && !d.gzip);
        assert_eq!(d.entries.len(), 1);
    }

    #[test]
    fn gzip_sitemap_is_decoded() {
        let xml = urlset(&["https://ex.test/zipped"]);
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(xml.as_bytes()).expect("write");
        let gz = enc.finish().expect("finish");
        let mock = Mock::default().route("https://ex.test/z.xml.gz", 200, &[], gz);
        let facts = run(
            &mock,
            opts(),
            Some("Sitemap: https://ex.test/z.xml.gz\n"),
            &[],
        );
        let z = doc(&facts, "https://ex.test/z.xml.gz");
        assert!(z.gzip && z.parse_ok);
        assert_eq!(z.entries.len(), 1);
    }

    #[test]
    fn oversized_document_is_refused_without_parsing() {
        let got = Got {
            status: 200,
            body: vec![b' '; MAX_DOCUMENT_BYTES + 1],
            ..Default::default()
        };
        let d = build_doc("https://ex.test/big.xml", &got, false, 0, MAX_ENTRIES_TOTAL);
        assert!(!d.parse_ok);
        assert!(d
            .parse_error
            .as_deref()
            .is_some_and(|e| e.contains("10 MiB")));
    }

    #[test]
    fn no_sitemap_gives_empty_facts() {
        let mock = Mock::default();
        let pages = vec![page("https://ex.test/extra", 200)];
        let facts = run(&mock, opts(), None, &pages);
        assert!(facts.documents.is_empty());
        assert!(facts.url_status.is_empty());
        assert!(facts.indexable_not_in_sitemap.is_empty());
        assert!(!facts.robots_declares_sitemap);
        // the general fallbacks, then the news ones
        assert_eq!(
            facts.requests_made,
            FALLBACK_PATHS.len() + NEWS_FALLBACK_PATHS.len()
        );
    }

    #[test]
    fn fallback_path_is_used_when_robots_names_none() {
        let mock = Mock::default().route(
            "https://ex.test/sitemap_index.xml",
            200,
            &[],
            urlset(&["https://ex.test/fb"]),
        );
        let facts = run(&mock, opts(), Some("User-agent: *\nDisallow:\n"), &[]);
        assert_eq!(facts.documents.len(), 1);
        assert_eq!(facts.documents[0].url, "https://ex.test/sitemap_index.xml");
        assert!(!facts.documents[0].declared_in_robots);
        assert_eq!(facts.documents[0].entries.len(), 1);
    }

    #[test]
    fn path_and_query_forms() {
        assert_eq!(path_and_query("https://ex.test/a?x=1"), "/a?x=1");
        assert_eq!(path_and_query("https://ex.test"), "/");
        assert_eq!(path_and_query("https://ex.test?x=1"), "/?x=1");
    }

    // ── News sitemap facts, shaped after the source suite's test_news_sitemap_check.py ────

    fn news_xml(entries: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
             <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" \
             xmlns:news=\"http://www.google.com/schemas/sitemap-news/0.9\">{entries}</urlset>"
        )
    }

    /// One entry as the source's `entry()` helper writes it: the same timestamp in `lastmod`
    /// and `news:publication_date`.
    fn news_entry(loc: &str, date: &str) -> String {
        format!(
            "<url><loc>{loc}</loc><lastmod>{date}</lastmod>\
             <news:news><news:publication><news:name>Example News</news:name>\
             <news:language>en</news:language></news:publication>\
             <news:publication_date>{date}</news:publication_date>\
             <news:title>Something happened today</news:title></news:news></url>"
        )
    }

    #[test]
    fn news_sitemap_is_detected_and_news_facts_are_kept() {
        let entries = [
            news_entry("https://ex.test/news/a", "2024-05-01T09:30:00Z"),
            news_entry("https://ex.test/news/b", "2024-05-01"),
            "<url><loc>https://ex.test/plain</loc></url>".to_string(),
        ]
        .join("");
        let mock = Mock::default().route("https://ex.test/news.xml", 200, &[], news_xml(&entries));
        let facts = run(
            &mock,
            opts(),
            Some("Sitemap: https://ex.test/news.xml\n"),
            &[],
        );
        assert_eq!(facts.documents.len(), 1);
        let doc = &facts.documents[0];
        assert!(doc.parse_ok && doc.is_news && doc.declared_in_robots);
        assert!(!doc.declared_via_index);
        // the document fetch plus the no-follow re-check; the three listed URLs the crawl
        // did not reach are probed too; no news fallback is tried once a news document exists
        assert_eq!(facts.requests_made, 5);
        assert_eq!(doc.direct_status, Some(200));
        assert_eq!(doc.direct_location, None);
        let a = &doc.entries[0];
        let news = a.news.as_ref().expect("news on entry a");
        assert_eq!(news.publication_name.as_deref(), Some("Example News"));
        assert_eq!(news.publication_language.as_deref(), Some("en"));
        assert_eq!(news.title.as_deref(), Some("Something happened today"));
        assert_eq!(a.news_date_instant, Some(1_714_555_800)); // 2024-05-01T09:30:00Z
                                                              // date-only publication date: midnight UTC
        assert_eq!(doc.entries[1].news_date_instant, Some(1_714_521_600));
        assert!(doc.entries[2].news.is_none());
        assert_eq!(doc.entries[2].news_date_instant, None);
        assert!(facts.collected_at > 0);
    }

    #[test]
    fn news_window_reads_publication_date_before_lastmod() {
        // lastmod is fresh and publication_date is 50 hours old: the protocol field decides.
        let fresh = "2026-12-22T12:00:00Z";
        let old = "2026-12-20T10:00:00Z";
        let entry = format!(
            "<url><loc>https://ex.test/news/y</loc><lastmod>{fresh}</lastmod>\
             <news:news><news:publication_date>{old}</news:publication_date></news:news></url>\
             <url><loc>https://ex.test/news/z</loc><lastmod>{fresh}</lastmod>\
             <news:news><news:publication_date>not-a-date</news:publication_date></news:news></url>\
             <url><loc>https://ex.test/news/w</loc><lastmod>{fresh}</lastmod>\
             <news:news><news:title>No date</news:title></news:news></url>"
        );
        let mock = Mock::default().route("https://ex.test/news.xml", 200, &[], news_xml(&entry));
        let facts = run(
            &mock,
            opts(),
            Some("Sitemap: https://ex.test/news.xml\n"),
            &[],
        );
        let doc = &facts.documents[0];
        // 2026-12-20T10:00:00Z
        assert_eq!(doc.entries[0].news_date_instant, Some(1_797_760_800));
        // an unreadable publication_date does not fall back to a readable lastmod
        assert_eq!(doc.entries[1].news_date_instant, None);
        // no publication_date: lastmod is the window's date
        assert_eq!(doc.entries[2].news_date_instant, Some(1_797_940_800));
    }

    #[test]
    fn redirected_news_sitemap_records_the_direct_status() {
        let body = news_xml(&news_entry(
            "https://ex.test/news/a",
            "2024-05-01T09:30:00Z",
        ));
        let mock = Mock::default()
            .route(
                "https://ex.test/news.xml",
                301,
                &[("Location", "/news-final")],
                "<html>moved</html>",
            )
            .route("https://ex.test/news-final", 200, &[], body);
        let facts = run(
            &mock,
            opts(),
            Some("Sitemap: https://ex.test/news.xml\n"),
            &[],
        );
        let doc = &facts.documents[0];
        // the traversal followed the redirect and parsed the final document
        assert!(doc.parse_ok && doc.is_news);
        assert_eq!(doc.status, 200);
        // the no-follow re-check saw the redirect
        assert_eq!(doc.direct_status, Some(301));
        assert_eq!(
            doc.direct_location.as_deref(),
            Some("https://ex.test/news-final")
        );
    }

    #[test]
    fn news_sitemap_reached_through_a_declared_index_is_declared_via_index() {
        let news = news_xml(&news_entry(
            "https://ex.test/news/a",
            "2024-05-01T09:30:00Z",
        ));
        let index =
            "<sitemapindex><sitemap><loc>https://ex.test/news.xml</loc></sitemap></sitemapindex>";
        let mock = Mock::default()
            .route("https://ex.test/sitemap_index.xml", 200, &[], index)
            .route("https://ex.test/news.xml", 200, &[], news);
        let facts = run(
            &mock,
            opts(),
            Some("Sitemap: https://ex.test/sitemap_index.xml\n"),
            &[],
        );
        assert_eq!(facts.documents.len(), 2);
        let doc = &facts.documents[1];
        assert!(!doc.declared_in_robots);
        assert!(doc.declared_via_index);
    }

    #[test]
    fn undeclared_news_sitemap_is_found_at_the_conventional_path() {
        let news = news_xml(&news_entry(
            "https://ex.test/news/a",
            "2024-05-01T09:30:00Z",
        ));
        let plain = urlset(&["https://ex.test/"]);
        let mock = Mock::default()
            .route("https://ex.test/sitemap.xml", 200, &[], plain)
            .route("https://ex.test/news-sitemap.xml", 200, &[], news);
        let facts = run(&mock, opts(), Some("User-agent: *\nAllow: /\n"), &[]);
        assert_eq!(facts.documents.len(), 2);
        let doc = &facts.documents[1];
        assert_eq!(doc.url, "https://ex.test/news-sitemap.xml");
        assert!(doc.is_news && doc.parse_ok);
        assert!(!doc.declared_in_robots && !doc.declared_via_index);
        assert_eq!(doc.direct_status, Some(200));
    }

    /// A document that declares the news namespace and carries no news element is a news document
    /// (its declaration is its claim), so the rules see it and report the missing elements: the
    /// collector's classification, not a hand-built fact (Orca item 782 review).
    #[test]
    fn a_declared_news_namespace_without_news_entries_is_a_news_document() {
        let declared_only = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
            <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" \
            xmlns:news=\"http://www.google.com/schemas/sitemap-news/0.9\">\
            <url><loc>https://ex.test/about</loc><lastmod>2024-05-01</lastmod></url>\
            <url><loc>https://ex.test/contact</loc><lastmod>2024-05-01</lastmod></url></urlset>";
        let mock =
            Mock::default().route("https://ex.test/news-sitemap.xml", 200, &[], declared_only);
        let facts = run(
            &mock,
            opts(),
            Some("Sitemap: https://ex.test/news-sitemap.xml\n"),
            &[],
        );
        let doc = &facts.documents[0];
        assert!(
            doc.parse_ok && doc.is_news,
            "the declaration makes it a news document"
        );
        assert!(doc.entries.iter().all(|e| e.news.is_none()));
        // and the rule over the collector's facts reports it
        let inputs = crate::seo_audit::SiteInputs {
            probes: crate::seo_rules::Probes {
                sitemaps: facts,
                ..Default::default()
            },
            ..Default::default()
        };
        let findings = crate::seo_rules::crawl::news_site_checks_for_test(&inputs);
        assert!(
            findings.iter().any(|f| f.code == "NEWS_SITEMAP_NOT_NEWS"),
            "{:?}",
            findings.iter().map(|f| f.code).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_non_news_answer_at_the_news_path_is_dropped() {
        // a soft 404 (200 HTML) and a plain urlset are not sitemap findings
        let soft = Mock::default().route(
            "https://ex.test/news-sitemap.xml",
            200,
            &[("Content-Type", "text/html")],
            "<html><body>Welcome</body></html>",
        );
        let facts = run(&soft, opts(), None, &[]);
        assert!(facts.documents.is_empty());
        let plain = Mock::default().route(
            "https://ex.test/news-sitemap.xml",
            200,
            &[],
            urlset(&["https://ex.test/"]),
        );
        let facts = run(&plain, opts(), None, &[]);
        assert!(facts.documents.is_empty());
        // the second conventional path is tried when the first answers nothing
        let second = Mock::default().route(
            "https://ex.test/sitemap-news.xml",
            200,
            &[],
            news_xml(&news_entry(
                "https://ex.test/news/a",
                "2024-05-01T09:30:00Z",
            )),
        );
        let facts = run(&second, opts(), None, &[]);
        assert_eq!(facts.documents.len(), 1);
        assert_eq!(facts.documents[0].url, "https://ex.test/sitemap-news.xml");
    }
}
