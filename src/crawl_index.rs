//! webfold crawl index — a local web graph built on webfold's own browser.
//!
//! The web is a primitive: nodes are pages, edges are links (apeiron's 4th face).
//! The crawl indexes the graph once; search runs off an INVERTED INDEX built
//! at insert time — a postings map from term to the pages containing it — so a
//! query touches only the pages that mention a query term, never every page in
//! the corpus. (The old module doc claimed "O(1) keyword index lookup"; that
//! was false — `search` was a linear sweep over every page. The honest
//! statement, now true: one hash lookup per query term, plus scoring over only
//! the union of those terms' postings lists. See [`CrawlIndex::search`].)

use crate::fetch::{FetchBackend, FetchOptions};
use crate::sitemap;
use crate::{links, render, resolve, to_blocks};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Why one URL could not be read. Closed set so callers can group and filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FailureCode {
    Timeout,
    Blocked,
    Http4xx,
    Http5xx,
    Dns,
    Tls,
    NotHtml,
    TooLarge,
    Other,
}

impl FailureCode {
    pub fn as_str(self) -> &'static str {
        match self {
            FailureCode::Timeout => "timeout",
            FailureCode::Blocked => "blocked",
            FailureCode::Http4xx => "http_4xx",
            FailureCode::Http5xx => "http_5xx",
            FailureCode::Dns => "dns",
            FailureCode::Tls => "tls",
            FailureCode::NotHtml => "not_html",
            FailureCode::TooLarge => "too_large",
            FailureCode::Other => "other",
        }
    }

    /// One short sentence a person can read; never the raw backend error.
    pub fn message(self) -> &'static str {
        match self {
            FailureCode::Timeout => "The site took too long to answer.",
            FailureCode::Blocked => "The site refused the request (blocked or rate limited).",
            FailureCode::Http4xx => "The page was not found or is not available.",
            FailureCode::Http5xx => "The site had a server error on this page.",
            FailureCode::Dns => "The site's address could not be found.",
            FailureCode::Tls => "A secure connection to the site could not be made.",
            FailureCode::NotHtml => "The page is not readable text.",
            FailureCode::TooLarge => "The page is too large to read.",
            FailureCode::Other => "The page could not be read.",
        }
    }

    /// Classify a backend error string. Backend errors are free text, so this is a
    /// best-effort match on the stable parts: `HTTP <status>` from `fetch_html` and
    /// the usual transport words.
    pub fn classify(err: &str) -> FailureCode {
        let e = err.to_ascii_lowercase();
        if let Some(rest) = e.strip_prefix("http ") {
            let status: u16 = rest
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            return match status {
                401 | 403 | 407 | 429 => FailureCode::Blocked,
                413 => FailureCode::TooLarge,
                400..=499 => FailureCode::Http4xx,
                500..=599 => FailureCode::Http5xx,
                _ => FailureCode::Other,
            };
        }
        if e.contains("timed out") || e.contains("timeout") || e.contains("deadline") {
            FailureCode::Timeout
        } else if e.contains("too large") || e.contains("exceeds") || e.contains("too big") {
            FailureCode::TooLarge
        } else if e.contains("blocked") || e.contains("policy") || e.contains("denied") {
            FailureCode::Blocked
        } else if e.contains("dns") || e.contains("resolve") || e.contains("lookup") {
            FailureCode::Dns
        } else if e.contains("tls") || e.contains("certificate") || e.contains("ssl") {
            FailureCode::Tls
        } else if e.contains("utf-8") || e.contains("content-type") || e.contains("not html") {
            FailureCode::NotHtml
        } else {
            FailureCode::Other
        }
    }
}

/// Default per-page fetch deadline (the native fetcher applies it to every hop and the body read together).
pub const DEFAULT_FETCH_TIMEOUT_MS: u64 = 20_000;
/// Largest original file a crawl keeps bytes for; a larger media file is recorded with `bytes: None`.
pub const MEDIA_CAP_BYTES: usize = 25 * 1024 * 1024;

struct RawFetch {
    content_type: Option<String>,
    body: Vec<u8>,
}

/// `true` for the content types a crawl records as media instead of reading as text: pdf, image, audio, video.
pub fn is_media_type(content_type: &str) -> bool {
    let ct = content_type.trim().to_ascii_lowercase();
    ct == "application/pdf"
        || ct.starts_with("image/")
        || ct.starts_with("audio/")
        || ct.starts_with("video/")
}

/// Content type from the first bytes, for responses that carry none (or `application/octet-stream`).
pub fn sniff_content_type(b: &[u8]) -> Option<&'static str> {
    let starts = |p: &[u8]| b.len() >= p.len() && &b[..p.len()] == p;
    if starts(b"%PDF-") {
        Some("application/pdf")
    } else if starts(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if starts(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if starts(b"GIF87a") || starts(b"GIF89a") {
        Some("image/gif")
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("image/webp")
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WAVE" {
        Some("audio/wav")
    } else if starts(b"ID3") || starts(b"\xff\xfb") {
        Some("audio/mpeg")
    } else if starts(b"OggS") {
        Some("audio/ogg")
    } else if starts(b"fLaC") {
        Some("audio/flac")
    } else if b.len() >= 12 && &b[4..8] == b"ftyp" {
        Some("video/mp4")
    } else if starts(b"\x1a\x45\xdf\xa3") {
        Some("video/webm")
    } else {
        None
    }
}

/// A non-text file the crawl reached (pdf, image, audio, video). Its original bytes are kept up to
/// [`MEDIA_CAP_BYTES`]; a larger file has `bytes: None` and `truncated: true`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrawlMedia {
    pub url: String,
    pub content_type: String,
    /// Size of the whole response body.
    pub size: usize,
    pub bytes: Option<Vec<u8>>,
    pub truncated: bool,
}

/// A URL the crawl reached for but could not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrawlFailure {
    pub url: String,
    /// What the response said it was, when there was a response.
    pub content_type: Option<String>,
    pub code: FailureCode,
    /// One short sentence (see [`FailureCode::message`]).
    pub message: String,
}

/// Everything a fail-open crawl learned, including what it could not read.
#[derive(Clone, Debug, Default)]
pub struct CrawlReport {
    /// URLs read, in the order they were read.
    pub fetched: Vec<String>,
    /// URLs that could not be read, with why.
    pub failed: Vec<CrawlFailure>,
    /// Non-text files reached (pdf, image, audio, video), with their original bytes. Not in `fetched`.
    pub media: Vec<CrawlMedia>,
    /// Content type of every URL that answered (HTML pages and media).
    pub content_types: HashMap<String, String>,
    /// For each discovered URL, the page it was first linked from (the seed has none).
    pub parents: HashMap<String, String>,
    /// Link depth of every URL that was attempted.
    pub depths: HashMap<String, usize>,
    /// Distinct URLs found (read, failed, or still queued).
    pub discovered: usize,
    /// The page limit stopped the crawl while readable URLs were still queued.
    pub capped: bool,
}

/// One page in the local web graph.
#[derive(Clone, Debug)]
pub struct PageNode {
    pub url: String,
    pub title: String,
    pub markdown: String,
    /// Term frequencies — frequency counter table.
    pub term_freq: apeiron::map::hashtrinity::Table<String, u32>,
    /// Total terms in the page — the undifferentiated drag U.
    pub total_terms: u64,
    /// AU-MAP-1 W0: the WARC coordinates of the capture this page
    /// came from. `None` when the page was built from a non-WARC
    /// source (a synthetic fixture, a `from_html` call by tests) or
    /// when the source has no WARC capture yet.
    pub archive: Option<crate::citation::ArchiveRef>,
    /// AU-MAP-1 W0: the licence the page was ingested under, when
    /// the rights layer could resolve one. The rights gate applies to
    /// the source contexts it was written for — code and dataset hosts
    /// (GitHub, GitLab, Kaggle, Hugging Face) and open-data portals,
    /// including the AU-L0 sources; see [`rights_governed`]. There
    /// `None` means the licence is unknown and, per the W0 rule
    /// "unknown = refuse to store content, map facts only", the node
    /// carries no text. Ordinary web pages are not rights-gated and
    /// keep `None` with their content.
    #[cfg(feature = "native")]
    pub license: Option<crate::au_l0::source::License>,
}

/// Hosts whose pages the rights gate governs: code and dataset hosts and open-data
/// portals (the AU-L0 sources among them). A host matches itself or any subdomain.
const RIGHTS_GOVERNED_HOSTS: &[&str] = &[
    "github.com",
    "githubusercontent.com",
    "gitlab.com",
    "kaggle.com",
    "huggingface.co",
    "hf.co",
    "data.gov.au",
    "data.nsw.gov.au",
    "open.nsw.gov.au",
    "data.vic.gov.au",
    "discover.data.vic.gov.au",
    "data.qld.gov.au",
    "data.sa.gov.au",
    "data.wa.gov.au",
    "catalogue.data.wa.gov.au",
    "data.act.gov.au",
    "data.nt.gov.au",
    "data.thelist.tas.gov.au",
    "listdata.thelist.tas.gov.au",
];

/// Whether `url` belongs to a source context the rights gate governs (see
/// `RIGHTS_GOVERNED_HOSTS`). Other web pages are indexed without the gate.
pub fn rights_governed(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host)
        .split(':')
        .next()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase();
    RIGHTS_GOVERNED_HOSTS.iter().any(|governed| {
        host == *governed
            || host
                .strip_suffix(governed)
                .is_some_and(|prefix| prefix.ends_with('.'))
    })
}

impl PageNode {
    /// The node a crawl stores: rights-gated (no archive, licence unknown, so map
    /// facts only) when [`rights_governed`] holds for `url`, otherwise
    /// [`PageNode::from_html`].
    pub fn from_crawl(url: &str, html: &str) -> Self {
        if rights_governed(url) {
            #[cfg(feature = "native")]
            {
                Self::with_rights(url, html, None, None)
            }
            #[cfg(not(feature = "native"))]
            {
                // Fail-closed: unknown licence drops extracted content and keeps map facts only.
                let mut node = Self::from_html(url, html);
                node.markdown.clear();
                node.term_freq = apeiron::map::hashtrinity::Table::new();
                node.total_terms = 0;
                node
            }
        } else {
            Self::from_html(url, html)
        }
    }

    /// Build a page node from raw HTML and its URL. No archive, no
    /// licence — tests and synthetic builders land here.
    pub fn from_html(url: &str, html: &str) -> Self {
        Self::from_html_with_options(
            url,
            html,
            &crate::html_extract::ExtractionOptions::default(),
        )
    }

    /// [`PageNode::from_html`] with an explicit extraction policy: `IncludeNonControlText` keeps the text of an
    /// ordinary form (its controls stay excluded), for pages whose content is wrapped in a form.
    pub fn from_html_with_options(
        url: &str,
        html: &str,
        options: &crate::html_extract::ExtractionOptions,
    ) -> Self {
        let blocks = crate::html_extract::to_blocks_with_options(html, url, options);
        let (markdown, _, _) = render(&blocks, None, 1);
        let title = extract_title(html, &markdown);
        let mut term_freq = apeiron::map::hashtrinity::Table::new();
        let mut total_terms = 0u64;
        for term in tokenize(&markdown) {
            crate::insert_with(&mut term_freq, term, 1, |new, old| new + old);
            total_terms += 1;
        }
        if total_terms == 0 {
            for term in tokenize(&title) {
                crate::insert_with(&mut term_freq, term, 1, |new, old| new + old);
                total_terms += 1;
            }
        }
        Self {
            url: url.to_string(),
            title,
            markdown,
            term_freq,
            total_terms,
            archive: None,
            #[cfg(feature = "native")]
            license: None,
        }
    }

    /// Build a page node with explicit `archive` and `license`
    /// coordinates. The W0 spec requires every record the index
    /// holds to carry both: the `archive` is the WARC pointer a
    /// future verifier can read from; the `license` is what the
    /// rights gate admitted the record under.
    ///
    /// When `license` is `None`, the `markdown` field is forced
    /// to the empty string — "unknown = refuse to store content,
    /// map facts only". The page still lands in the index so the
    /// graph (URL, title, outlinks) stays intact, but the
    /// extracted text is dropped at the gate.
    #[cfg(feature = "native")]
    pub fn with_rights(
        url: &str,
        html: &str,
        archive: Option<crate::citation::ArchiveRef>,
        license: Option<crate::au_l0::source::License>,
    ) -> Self {
        let mut node = Self::from_html(url, html);
        node.archive = archive;
        node.license = license.clone();
        if license.is_none() {
            // Fail-closed: the rights gate did not prime a licence
            // for this record, so the content is dropped and the
            // node is reduced to its map facts.
            node.markdown.clear();
            node.term_freq = apeiron::map::hashtrinity::Table::new();
            node.total_terms = 0;
        }
        node
    }
}

/// Search result over the local index.
#[derive(Clone, Debug)]
pub struct SearchResult {
    pub url: String,
    pub title: String,
    pub score: f64,
    pub matches: u32,
}

/// A local web index: pages (nodes) + links (edges). Built and searched on webfold
/// alone — no external search engine.
/// `B: ?Sized` — the MCP server holds one shared backend behind `Arc<dyn FetchBackend>` and the
/// CLI holds a concrete `NativeFetcher`; both are the same index, so the backend rides an `Arc`
/// (fetch is `&self`, never consumed). MR !8 wrote `CrawlIndex<dyn FetchBackend>` at mcp.rs:424
/// against the old `B: Sized` field, which never compiled — this is the repair.
pub struct CrawlIndex<B: FetchBackend + ?Sized> {
    backend: Arc<B>,
    /// Per-page deadline passed to the backend (whole fetch: every hop and the body read).
    fetch_timeout_ms: u64,
    /// Pages keyed by normalized URL — the B face (Map replace).
    pages: apeiron::map::hashtrinity::Table<String, PageNode>,
    /// Adjacency list — the 4th face (graph, loop-merge `++`).
    adj: apeiron::map::hashtrinity::Table<String, Vec<String>>,
    /// Seen URLs — the NB face (Set).
    seen: apeiron::map::hashtrinity::Table<String, bool>,
    /// Inverted index: term → [(page slot, term frequency)], in insertion
    /// order. Built at insert time ([`CrawlIndex::add`] and `crawl`), which is
    /// what turns `search` from a corpus-wide sweep into one hash lookup per
    /// query term. A plain `HashMap` rather than a `apeiron::map::hashtrinity::Table`
    /// because the postings value is a growing `Vec`, and `Table`'s merge face
    /// is for commutative value merges, not ordered append.
    postings: HashMap<String, Vec<(u32, u32)>>,
    /// Slot index (parallel to `page_slots`) — the small slice of a page
    /// `search` needs to score it. Postings carry the slot, not the URL, so
    /// scoring a hit is an array index: no string hashing and no allocation
    /// per candidate, which is what makes the postings walk cheaper than a
    /// sweep that has to touch every page's term table.
    page_lite: Vec<PageLite>,
    /// Slot index by URL — lets `add` replace a page in place instead of
    /// appending a duplicate.
    slot_of: HashMap<String, u32>,
    /// Per-slot term list, so re-inserting a page (same URL, new content) can
    /// retract its old postings in O(terms of that page) instead of
    /// O(total postings). Without this, `add` called twice for one URL would
    /// double that page's match counts — a scoring difference from the old
    /// sweep, which keyed off the page itself and so simply replaced it.
    slot_terms: Vec<Vec<String>>,
    /// URL per slot, in insertion order — the output order for equal scores.
    page_slots: Vec<String>,
}

/// The per-page fields `search` reads. A copy, not a view: `search` takes
/// `&self`, and indexing into this by slot is what keeps the postings walk
/// free of per-hit hashing. The equivalence test against `search_linear` is
/// what proves the copy never drifts from `pages`.
#[derive(Clone, Debug)]
struct PageLite {
    title: String,
    total_terms: u64,
}

impl<B: FetchBackend + ?Sized> CrawlIndex<B> {
    pub fn new(backend: Arc<B>) -> Self {
        Self {
            backend,
            fetch_timeout_ms: DEFAULT_FETCH_TIMEOUT_MS,
            pages: apeiron::map::hashtrinity::Table::new(),
            adj: apeiron::map::hashtrinity::Table::new(),
            seen: apeiron::map::hashtrinity::Table::new(),
            postings: HashMap::new(),
            page_lite: Vec::new(),
            slot_of: HashMap::new(),
            slot_terms: Vec::new(),
            page_slots: Vec::new(),
        }
    }

    /// Per-page fetch deadline in milliseconds (default [`DEFAULT_FETCH_TIMEOUT_MS`]). A page that does not
    /// answer in time is a `timeout` failure in the report, not a failed crawl.
    pub fn with_fetch_timeout_ms(mut self, ms: u64) -> Self {
        self.fetch_timeout_ms = ms.max(1);
        self
    }

    /// Crawl from `seed` up to `max_pages` within `max_depth` hops, staying on the
    /// same origin. Returns the URLs that were actually fetched. Pages that fail
    /// are skipped; use [`CrawlIndex::crawl_report`] to see which and why.
    pub async fn crawl(
        &mut self,
        seed: &str,
        max_pages: usize,
        max_depth: usize,
    ) -> Result<Vec<String>, String> {
        Ok(self
            .crawl_report(seed, Some(max_pages), max_depth)
            .await
            .fetched)
    }

    /// Fail-open crawl: never returns an error for a page problem. Every URL that
    /// could not be read is reported in [`CrawlReport::failed`] with a classified
    /// code and a one-sentence message, and everything that could be read is kept.
    /// `max_pages = None` crawls until the frontier is empty (still bounded by
    /// `max_depth`); asking for more pages than the site has simply ends the crawl.
    /// The frontier is breadth-first, so a page cap samples the whole site near the
    /// seed instead of following one deep branch.
    pub async fn crawl_report(
        &mut self,
        seed: &str,
        max_pages: Option<usize>,
        max_depth: usize,
    ) -> CrawlReport {
        let origin = origin_of(seed);
        let mut queue: std::collections::VecDeque<(String, usize)> =
            std::collections::VecDeque::new();
        queue.push_back((seed.to_string(), 0));
        let mut report = CrawlReport::default();
        let mut known: HashSet<String> = HashSet::new();
        known.insert(seed.to_string());
        let limit = max_pages.unwrap_or(usize::MAX);
        // robots.txt of the origin: a path it disallows is not fetched. A missing or unreadable file
        // allows everything, as the standard says.
        let robots = self.robots(&origin).await;

        while let Some((url, depth)) = queue.pop_front() {
            if report.fetched.len() >= limit {
                // Put it back so `capped` sees the unread frontier.
                queue.push_front((url, depth));
                break;
            }
            if depth > max_depth {
                continue;
            }
            if self.seen.has(&url) {
                continue;
            }
            if !robots.allows(&path_and_query(&url)) {
                self.seen.mark(url.clone());
                continue;
            }
            self.seen.mark(url.clone());

            let raw = match self.fetch_raw(&url).await {
                Ok(r) => r,
                Err((e, content_type)) => {
                    let code = FailureCode::classify(&e);
                    report.failed.push(CrawlFailure {
                        url: url.clone(),
                        content_type,
                        code,
                        message: code.message().to_string(),
                    });
                    report.depths.insert(url, depth);
                    continue;
                }
            };
            if let Some(ct) = &raw.content_type {
                report.content_types.insert(url.clone(), ct.clone());
            }
            if raw.content_type.as_deref().is_some_and(is_media_type) {
                let size = raw.body.len();
                let keep = size <= MEDIA_CAP_BYTES;
                report.media.push(CrawlMedia {
                    url: url.clone(),
                    content_type: raw.content_type.clone().unwrap_or_default(),
                    size,
                    bytes: keep.then_some(raw.body),
                    truncated: !keep,
                });
                report.depths.insert(url, depth);
                continue;
            }
            let html = match String::from_utf8(raw.body) {
                Ok(h) => h,
                Err(_) => {
                    report.failed.push(CrawlFailure {
                        url: url.clone(),
                        content_type: raw.content_type,
                        code: FailureCode::NotHtml,
                        message: FailureCode::NotHtml.message().to_string(),
                    });
                    report.depths.insert(url, depth);
                    continue;
                }
            };

            let blocks = to_blocks(&html, &url);
            let mut outlinks: Vec<String> = links(&blocks)
                .into_iter()
                // Drop fragment-only and non-http(s) scheme links BEFORE the
                // origin check: the network backend's destination policy
                // rejects `#main-content` with "no scheme" errors, and
                // `javascript:`, `mailto:`, `tel:`, `data:`, `file:`, `blob:`
                // must never be queued. The `file://` exemption is handled
                // by the backend itself, not here.
                .filter(|l| is_crawlable_link(l))
                .filter(|l| same_origin(&origin, l))
                .map(|l| normalize_url(&url, &l))
                // After `normalize_url`, an absolute URL has been resolved
                // against the page URL. A fragment-only relative link can
                // survive normalization as `#foo` (no scheme); drop it
                // here as a final guard.
                .filter(|l| !l.starts_with('#'))
                .collect();
            outlinks.sort();
            outlinks.dedup();

            let page = PageNode::from_crawl(&url, &html);
            self.index_page(url.clone(), page);
            self.adj
                .insert_with(url.clone(), outlinks.clone(), |new, old| {
                    let mut merged = old;
                    merged.extend(new);
                    merged.sort();
                    merged.dedup();
                    merged
                });
            report.depths.insert(url.clone(), depth);
            report.fetched.push(url.clone());

            for link in outlinks {
                if !self.seen.has(&link) {
                    if known.insert(link.clone()) {
                        report.parents.insert(link.clone(), url.clone());
                    }
                    queue.push_back((link, depth + 1));
                }
            }
        }

        report.discovered = known.len();
        // Capped = we stopped because of the page limit with readable frontier left.
        report.capped = queue
            .iter()
            .any(|(u, d)| *d <= max_depth && !self.seen.has(u));
        report
    }

    /// Layered URL discovery, ported from webclaw's `map.rs`
    /// (`0xMassi/webclaw`, `crates/webclaw-fetch/src/map.rs`): try the site's
    /// sitemap first — authoritative, carries lastmod/changefreq/priority —
    /// and only when it's thin or absent, run a bounded same-origin crawl and
    /// harvest URLs from *three* places: every link found on a fetched page,
    /// the fetched-page URLs themselves, and whatever's left in the frontier
    /// when `max_crawl_pages` is hit (queued but never fetched). That last
    /// bucket is the actual payoff — it's what turns a 150-page crawl budget
    /// into a map of thousands of URLs on a link-dense, sitemap-poor site,
    /// without raising the fetch budget at all.
    ///
    /// Sitemap discovery here only tries the conventional `{origin}/sitemap.xml`
    /// — webfold has no robots.txt `Sitemap:` directive parser yet, so a site
    /// whose sitemap lives elsewhere falls straight through to the crawl
    /// fallback below, same as a site with no sitemap at all. That's a real,
    /// known gap, not a silently accepted approximation.
    #[cfg(feature = "native")]
    pub async fn map(&mut self, seed: &str, opts: &MapOptions) -> Vec<sitemap::SitemapEntry> {
        let origin = origin_of(seed);

        // Layer 1: sitemap.
        let sitemap_url = format!("{origin}/sitemap.xml");
        let mut entries = tokio::task::spawn_blocking(move || sitemap::fetch_sitemap(&sitemap_url))
            .await
            .unwrap_or_else(|_| Ok(Vec::new()))
            .unwrap_or_default();

        // Cross-layer dedup set, canonicalized the same way crawl-discovered
        // URLs will be — so a sitemap entry for `/about` correctly absorbs a
        // crawl-discovered `/about/`.
        let mut seen: HashSet<String> = entries
            .iter()
            .map(|e| canonical_for_dedup(&e.loc))
            .collect();

        // Layer 2: bounded crawl fallback, only when the sitemap came up thin.
        if !opts.crawl_fallback || entries.len() >= opts.min_sitemap_urls {
            return entries;
        }

        let mut queue: Vec<(String, usize)> = vec![(seed.to_string(), 0)];
        let mut fetched_count = 0usize;
        let mut discovered: Vec<String> = Vec::new();
        // robots.txt of the origin: a path it disallows is not fetched (the same rule the crawl follows).
        let robots = self.robots(&origin).await;

        while let Some((url, depth)) = queue.pop() {
            if fetched_count >= opts.max_crawl_pages {
                // The remaining frontier — this is "the gold" per webclaw's
                // own doc comment: harvested for free, not bound by the fetch cap.
                discovered.extend(queue.into_iter().map(|(u, _)| u));
                break;
            }
            if depth > opts.crawl_depth || self.seen.has(&url) {
                continue;
            }
            if !robots.allows(&path_and_query(&url)) {
                self.seen.mark(url.clone());
                continue;
            }
            self.seen.mark(url.clone());

            let html = match self.fetch_html(&url).await {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("map fetch failed: {url}: {e}");
                    continue;
                }
            };
            fetched_count += 1;
            discovered.push(url.clone());

            let blocks = to_blocks(&html, &url);
            for link in links(&blocks) {
                if !is_crawlable_link(&link) {
                    continue;
                }
                let abs = normalize_url(&url, &link);
                if abs.starts_with('#') {
                    continue;
                }
                discovered.push(abs.clone());
                if same_origin(&origin, &abs) && !self.seen.has(&abs) {
                    queue.push((abs, depth + 1));
                }
            }
        }

        append_crawl_discovered(&mut entries, &mut seen, discovered, &origin);
        entries
    }

    /// Search the local index for `query`, returning the top `n` results by relevance score.
    ///
    /// Cost: one hash lookup per query term, then work proportional to the
    /// number of postings those terms have — NOT to the size of the corpus.
    /// ([`search_linear`](Self::search_linear) is the previous corpus-wide
    /// sweep, kept as the reference implementation this is pinned against.)
    ///
    /// The score formula is unchanged from the old sweep: boundary matches over
    /// total terms, `b / u.ln_1p()`. The one deliberate difference is tie
    /// ordering — the old sweep emitted equal-scoring pages in hash-table
    /// iteration order, the inverted index emits them in insertion order.
    /// Scores are identical; only the order of EQUAL scores is now defined
    /// rather than incidental.
    pub fn search(&self, query: &str, n: usize) -> Vec<SearchResult> {
        let qterms: Vec<String> = tokenize(query).collect();
        if qterms.is_empty() {
            return Vec::new();
        }

        // Accumulate per-page match counts from the postings lists only —
        // never touching a page the query terms do not mention.
        let mut matches_by_slot: HashMap<u32, u32> = HashMap::new();
        // Slot order of first match — the only thing that makes equal scores
        // come out in a defined (insertion) order.
        let mut order: Vec<u32> = Vec::new();
        for qt in &qterms {
            let Some(postings) = self.postings.get(qt) else {
                continue;
            };
            for (slot, tf) in postings {
                match matches_by_slot.get_mut(slot) {
                    Some(hit) => *hit += *tf,
                    None => {
                        matches_by_slot.insert(*slot, *tf);
                        order.push(*slot);
                    }
                }
            }
        }

        let mut results: Vec<SearchResult> = Vec::with_capacity(order.len());
        for slot in order {
            let matches = matches_by_slot.get(&slot).copied().unwrap_or(0);
            if matches == 0 {
                continue;
            }
            let Some(lite) = self.page_lite.get(slot as usize) else {
                // A posting without a page slot is a corrupt index; skip
                // rather than score against nothing.
                continue;
            };
            // Relevance score = boundary matches over total terms.
            // Add a small prior so very short pages don't dominate.
            let b = matches as f64;
            let u = (lite.total_terms as f64).max(1.0);
            let score = b / u.ln_1p();
            results.push(SearchResult {
                url: self.page_slots[slot as usize].clone(),
                title: lite.title.clone(),
                score,
                matches,
            });
        }

        results.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        results.truncate(n);
        results
    }

    /// The pre-2026-10 implementation: a linear sweep over every page, scoring
    /// the page's own term-frequency table. Kept as the reference semantics
    /// `search` must reproduce — NOT as a fallback, and not called from any
    /// production path. `inverted_search_matches_linear_sweep_on_synthetic_corpus`
    /// pins the equivalence;
    /// `inverted_search_beats_linear_sweep_on_synthetic_corpus` measures the
    /// difference on the same held-out data.
    pub fn search_linear(&self, query: &str, n: usize) -> Vec<SearchResult> {
        let qterms: Vec<String> = tokenize(query).collect();
        if qterms.is_empty() {
            return Vec::new();
        }
        let mut results: Vec<SearchResult> = Vec::new();
        for (url, page) in self.pages.iter() {
            let mut matches = 0u32;
            for qt in &qterms {
                if let Some(&c) = page.term_freq.get(qt) {
                    matches += c;
                }
            }
            if matches == 0 {
                continue;
            }
            // Relevance score = query-term matches over log(1 + total terms). There is no
            // inverse document frequency, no term saturation and no length normalisation beyond
            // the log, so a term that appears in every page scores as highly as a rare one. This
            // is a ranking for one crawl of a few pages, not a scored full-text index.
            let b = matches as f64;
            let u = (page.total_terms as f64).max(1.0);
            let score = b / u.ln_1p();
            results.push(SearchResult {
                url: url.clone(),
                title: page.title.clone(),
                score,
                matches,
            });
        }
        results.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        results.truncate(n);
        results
    }

    /// Fetch a URL keeping the status, content type and original bytes. A transport error or an HTTP status >= 400
    /// is `Err((message, content_type))`; the content type is what the response said, when there was a response.
    async fn fetch_raw(&self, url: &str) -> Result<RawFetch, (String, Option<String>)> {
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 10,
            timeout_ms: self.fetch_timeout_ms,
            ..Default::default()
        };
        let resp = self
            .backend
            .fetch(url, &opts)
            .await
            .map_err(|e| (e, None))?;
        let header_ct = resp
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
            .map(|(_, v)| {
                v.split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase()
            })
            .filter(|v| !v.is_empty());
        let content_type = match header_ct {
            Some(ct) if ct != "application/octet-stream" && ct != "binary/octet-stream" => Some(ct),
            other => sniff_content_type(&resp.body).map(str::to_string).or(other),
        };
        if resp.status >= 400 {
            return Err((format!("HTTP {}", resp.status), content_type));
        }
        Ok(RawFetch {
            content_type,
            body: resp.body,
        })
    }

    /// Fetch raw HTML for a URL.
    /// The origin's robots.txt, parsed. A missing, unreadable or non-text answer allows everything.
    async fn robots(&self, origin: &str) -> crate::crawl_plan::Robots {
        if !origin.starts_with("http://") && !origin.starts_with("https://") {
            return crate::crawl_plan::Robots::default();
        }
        let url = format!("{origin}/robots.txt");
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 5,
            timeout_ms: 10000,
            ..Default::default()
        };
        match self.backend.fetch(&url, &opts).await {
            Ok(response) if response.status < 400 => {
                crate::crawl_plan::Robots::parse(&String::from_utf8_lossy(&response.body))
            }
            _ => crate::crawl_plan::Robots::default(),
        }
    }

    async fn fetch_html(&self, url: &str) -> Result<String, String> {
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 10,
            timeout_ms: 30000,
            ..Default::default()
        };
        let resp = self.backend.fetch(url, &opts).await?;
        if resp.status >= 400 {
            return Err(format!("HTTP {}", resp.status));
        }
        String::from_utf8(resp.body).map_err(|_| "invalid utf-8".to_string())
    }

    /// Read a page node by URL, if it has been crawled.
    pub fn get_page(&self, url: &str) -> Option<&PageNode> {
        let key = url.to_string();
        self.pages.get(&key)
    }

    /// Iterate over all crawled pages.
    pub fn iter_pages(&self) -> impl Iterator<Item = (&String, &PageNode)> {
        self.pages.iter()
    }

    /// Return the same-origin outgoing links recorded for a crawled page.
    pub fn outlinks(&self, url: &str) -> Vec<String> {
        let key = url.to_string();
        self.adj.get(&key).cloned().unwrap_or_default()
    }

    /// Add a page to the index (B face — Map replace) and index its terms.
    pub fn add(&mut self, url: String, page: PageNode) {
        self.index_page(url, page);
    }

    /// Insert one page and fold its terms into the postings map. Single write
    /// point: both `add` and `crawl` go through here, so a page can never land
    /// in `pages` without landing in `postings` too.
    fn index_page(&mut self, url: String, page: PageNode) {
        let lite = PageLite {
            title: page.title.clone(),
            total_terms: page.total_terms,
        };
        let slot = match self.slot_of.get(&url) {
            Some(&slot) => slot,
            None => {
                let slot = u32::try_from(self.page_slots.len()).unwrap_or(u32::MAX);
                self.page_slots.push(url.clone());
                self.page_lite.push(lite.clone());
                self.slot_terms.push(Vec::new());
                self.slot_of.insert(url.clone(), slot);
                slot
            }
        };
        self.retract_slot(slot);
        let mut terms: Vec<String> = Vec::with_capacity(page.term_freq.len());
        for (term, tf) in page.term_freq.iter() {
            self.postings
                .entry(term.clone())
                .or_default()
                .push((slot, *tf));
            terms.push(term.clone());
        }
        self.slot_terms[slot as usize] = terms;
        self.page_lite[slot as usize] = lite;
        self.pages.put(url, page);
    }

    /// Retract a slot's postings so a re-insert replaces rather than adds.
    fn retract_slot(&mut self, slot: u32) {
        let Some(terms) = self.slot_terms.get_mut(slot as usize) else {
            return;
        };
        let old = std::mem::take(terms);
        for term in old {
            let Some(list) = self.postings.get_mut(&term) else {
                continue;
            };
            list.retain(|(s, _)| *s != slot);
            if list.is_empty() {
                self.postings.remove(&term);
            }
        }
    }

    /// Number of distinct terms in the inverted index.
    pub fn indexed_terms(&self) -> usize {
        self.postings.len()
    }

    /// Total postings (term, page) pairs — the work a single-term lookup
    /// walks.
    pub fn posting_count(&self) -> usize {
        self.postings.values().map(Vec::len).sum()
    }

    /// Project the internal postings map to the public
    /// [`crate::postings::Postings`] shape. This is the bridge for
    /// iotadb, modelfold, and webfold-api: those crates consume
    /// the stable public API without depending on
    /// `CrawlIndex`'s internal HashMap<String, Vec<(u32, u32)>>.
    ///
    /// The `doc_id` mapping is the page's `slot` (the internal
    /// u32 index into `page_slots` / `page_lite`). The buyer's
    /// downstream crate can resolve slot → URL via the
    /// `iter_pages()` iterator.
    pub fn postings(&self) -> crate::postings::Postings {
        use crate::postings::Postings;
        let mut out = Postings::new();
        for (term, postings) in &self.postings {
            for (slot, tf) in postings {
                out.insert(term, *slot as u64, *tf);
            }
        }
        out
    }

    /// Number of pages currently indexed.
    pub fn len(&self) -> usize {
        self.pages.len()
    }

    /// Whether the index is empty.
    pub fn is_empty(&self) -> bool {
        self.pages.len() == 0
    }
}

/// Lower-case token stream over alphabetic words.
fn tokenize(text: &str) -> impl Iterator<Item = String> + use<'_> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty() && s.len() > 2)
        .map(|s| s.to_lowercase().to_string())
}

/// Extract title from `<title>` or first markdown heading.
fn extract_title(html: &str, markdown: &str) -> String {
    if let Some(start) = html.find("<title>") {
        if let Some(end) = html[start..].find("</title>") {
            return html[start + 7..start + end].trim().to_string();
        }
    }
    for line in markdown.lines() {
        let t = line.trim();
        if t.starts_with("# ") {
            return t[2..].trim().to_string();
        }
    }
    String::new()
}

/// Origin of a URL (scheme + host). `file://` has no host component — the closest local analog
/// of an HTTP origin is the containing directory, so `map()`'s `{origin}/sitemap.xml` resolves
/// next to the seed file (`.../site/sitemap.xml`) instead of collapsing to `file:///sitemap.xml`
/// for every fixture regardless of path (the generic scheme+host rule below gives every `file://`
/// URL an empty host, since the path always starts immediately after `//`). Only affects
/// `map()`'s sitemap-URL construction — `crawl()`'s `same_origin` never calls this for `file://`
/// links (they're relative-by-definition per `same_origin`'s own non-http branch), so this is
/// additive: zero behavior change for the existing http(s) path.
/// The path and query of a URL, as robots.txt rules are matched against.
fn path_and_query(url: &str) -> String {
    let rest = match url.find("://") {
        Some(index) => &url[index + 3..],
        None => url,
    };
    match rest.find('/') {
        Some(index) => rest[index..].to_string(),
        None => "/".to_string(),
    }
}

fn origin_of(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("file://") {
        let dir_end = rest.rfind('/').unwrap_or(0);
        return format!("file://{}", &rest[..dir_end]);
    }
    let scheme_end = url.find("://").map(|i| i + 3).unwrap_or(0);
    let rest = &url[scheme_end..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    format!("{}{}", &url[..scheme_end], &rest[..host_end])
}

fn same_origin(origin: &str, url: &str) -> bool {
    if url.starts_with("http://") || url.starts_with("https://") {
        origin_of(url) == origin
    } else {
        // Relative URL — same origin by definition.
        true
    }
}

/// Outlink is something the crawler can actually visit. Strips:
///   - empty / whitespace-only hrefs (browsers treat as self)
///   - fragment-only hrefs like `#main-content` (in-page anchors; the
///     destination policy rejects them with "no scheme")
///
/// Note: this intentionally does NOT reject `javascript:`, `mailto:`,
/// `file:`, etc. — the file backend needs `file://` to work, and the
/// network backend's destination policy already rejects anything that
/// isn't `http(s)` with a clear error. Filtering here would break
/// `FileFetchBackend` (the offline path).
fn is_crawlable_link(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.starts_with('#') {
        return false;
    }
    true
}

fn normalize_url(base: &str, url: &str) -> String {
    if url.starts_with("http://") || url.starts_with("https://") {
        url.to_string()
    } else {
        resolve(base, url)
    }
}

/// Tuning knobs for native layered sitemap and crawl discovery. Mirrors
/// webclaw's `MapOptions` (same defaults) — see `map`'s own doc comment for
/// what each layer does.
#[derive(Debug, Clone)]
pub struct MapOptions {
    /// Hard cap on pages the fallback crawl will actually fetch. The frontier
    /// harvest means the returned URL count is typically far larger than this.
    pub max_crawl_pages: usize,
    /// How many link-hops the fallback crawl follows from the seed.
    pub crawl_depth: usize,
    /// Sitemap-URL count below which the crawl fallback kicks in. A site with
    /// a rich sitemap (≥ this many URLs) skips the crawl entirely.
    pub min_sitemap_urls: usize,
    /// Master switch for the crawl fallback. `false` behaves exactly like
    /// sitemap-only discovery.
    pub crawl_fallback: bool,
}

impl Default for MapOptions {
    fn default() -> Self {
        Self {
            max_crawl_pages: 150,
            crawl_depth: 2,
            min_sitemap_urls: 200,
            crawl_fallback: true,
        }
    }
}

/// Canonical form used only for cross-layer dedup (sitemap vs. crawl-discovered
/// URLs) — strips the fragment and a single trailing slash, mirroring
/// webclaw's `crawler::normalize`. Crawl-discovered entries are stored in this
/// form (they have no sitemap-supplied "original" spelling to preserve);
/// sitemap entries keep their original `.loc` and are only canonicalized for
/// the membership check.
fn canonical_for_dedup(url: &str) -> String {
    let without_fragment = url.split('#').next().unwrap_or(url);
    if without_fragment.ends_with('/') && !without_fragment.ends_with("://") {
        without_fragment[..without_fragment.len() - 1].to_string()
    } else {
        without_fragment.to_string()
    }
}

/// Append crawl-discovered URLs to `entries`, same-origin-filtered and
/// deduplicated (by [`canonical_for_dedup`]) against what's already there.
/// Split out from [`CrawlIndex::map`] so the union/dedup/origin logic is
/// unit-testable without a network call — ported from webclaw's
/// `append_crawled`.
fn append_crawl_discovered(
    entries: &mut Vec<sitemap::SitemapEntry>,
    seen: &mut HashSet<String>,
    discovered: impl IntoIterator<Item = String>,
    origin: &str,
) {
    for raw in discovered {
        if !same_origin(origin, &raw) {
            continue;
        }
        let canon = canonical_for_dedup(&raw);
        if seen.insert(canon.clone()) {
            entries.push(sitemap::SitemapEntry {
                loc: canon,
                lastmod: None,
                changefreq: None,
                priority: 0.5,
            });
        }
    }
}

#[cfg(feature = "native")]
pub mod json_records;

#[cfg(test)]
mod tests;
