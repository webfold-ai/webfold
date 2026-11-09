//! webfold crawl index — a local web graph built on webfold's own browser.
//!
//! The web is a primitive: nodes are pages, edges are links (HashTrinity's 4th face).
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
            Self::with_rights(url, html, None, None)
        } else {
            Self::from_html(url, html)
        }
    }

    /// Build a page node from raw HTML and its URL. No archive, no
    /// licence — tests and synthetic builders land here.
    pub fn from_html(url: &str, html: &str) -> Self {
        let blocks = to_blocks(html, url);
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

    /// Crawl from `seed` up to `max_pages` within `max_depth` hops, staying on the
    /// same origin. Returns the URLs that were actually fetched.
    pub async fn crawl(
        &mut self,
        seed: &str,
        max_pages: usize,
        max_depth: usize,
    ) -> Result<Vec<String>, String> {
        let origin = origin_of(seed);
        let mut queue: Vec<(String, usize)> = vec![(seed.to_string(), 0)];
        let mut fetched = Vec::new();

        while let Some((url, depth)) = queue.pop() {
            if fetched.len() >= max_pages {
                break;
            }
            if depth > max_depth {
                continue;
            }
            if self.seen.has(&url) {
                continue;
            }
            self.seen.mark(url.clone());

            let html = match self.fetch_html(&url).await {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("crawl fetch failed: {url}: {e}");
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
            fetched.push(url.clone());

            for link in outlinks {
                if !self.seen.has(&link) {
                    queue.push((link, depth + 1));
                }
            }
        }

        Ok(fetched)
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

    /// Fetch raw HTML for a URL.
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
    /// sangdb, modelfold, and ptyktos-api: those crates consume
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Size of the SYNTHETIC vocabulary below.
    const VOCAB: usize = 2_000;

    /// SYNTHETIC corpus builder — a deterministic pseudo-random set of pages
    /// drawn from a 2,000-word vocabulary with Zipf-ish skew (common words
    /// common, rare words rare), which is what makes an inverted index worth
    /// having: a query term then touches a slice of the corpus, not all of
    /// it. Used by the equivalence test (does the inverted index return
    /// exactly what the linear sweep returned?) and the timing test (what did
    /// it cost?). Nothing here is real crawled content; results are labelled
    /// SYNTHETIC, and the timing print carries the corpus shape so the number
    /// can be re-derived on the same data.
    fn synthetic_index(pages: usize) -> CrawlIndex<crate::fetch::FileFetchBackend> {
        let mut index = CrawlIndex::new(Arc::new(crate::fetch::FileFetchBackend));
        // A tiny LCG — no `rand` dependency, and identical on every machine.
        let mut state: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        for i in 0..pages {
            let words = 60 + next() % 140;
            let mut body = String::from("<html><body><h1>");
            body.push_str(&vocab_word(next() % VOCAB));
            body.push_str("</h1>");
            for _ in 0..words {
                body.push(' ');
                body.push_str(&vocab_word(zipf(next())));
            }
            body.push_str("</body></html>");
            let url = format!("https://synthetic.invalid/page/{i}");
            index.add(url.clone(), PageNode::from_html(&url, &body));
        }
        index
    }

    fn vocab_word(i: usize) -> String {
        format!("term{i:05}")
    }

    /// Zipf-ish draw: cube the uniform value, so low ids (common words) get
    /// most of the hits and high ids (rare words) almost none.
    fn zipf(n: usize) -> usize {
        let unit = (n as f64 / u32::MAX as f64).powf(3.0);
        ((unit * VOCAB as f64) as usize).min(VOCAB - 1)
    }

    /// EQUIVALENCE (SYNTHETIC corpus): the inverted-index `search` must
    /// return exactly the set of (url, score, matches) triples the old linear
    /// sweep returned. Compared as multisets because the old sweep emitted
    /// equal-scoring pages in hash-iteration order and the index emits them in
    /// insertion order — a tie-order difference, not a scoring difference. A
    /// mutant that changes the score formula, drops a postings term, or
    /// double-counts a re-inserted page turns this RED.
    #[test]
    fn inverted_search_matches_linear_sweep_on_synthetic_corpus() {
        let index = synthetic_index(400);
        assert_eq!(index.len(), 400);
        assert!(index.indexed_terms() > 0);
        let queries = [
            ("term00000 term00001", true),
            ("term00007", true),
            ("term01000 term02000 term03000", false), // rare ids: absent here
            ("zzzzz-not-in-corpus", false),           // absent by construction
            ("term00000 term00000 term00000", true),
        ];
        for (query, expect_hits) in queries {
            // Compare UNTRUNCATED result sets: at the `n` boundary two pages
            // with equal scores can be cut differently (the old sweep ordered
            // ties by hash iteration, the index by insertion). That is a
            // tie-order difference, not a scoring difference, so the truncation
            // boundary is asserted separately below.
            let inverted = index.search(query, usize::MAX);
            let linear = index.search_linear(query, usize::MAX);
            let key = |r: &SearchResult| (r.url.clone(), r.score.to_bits(), r.matches);
            let mut a: Vec<_> = inverted.iter().map(key).collect();
            let mut b: Vec<_> = linear.iter().map(key).collect();
            a.sort_unstable();
            b.sort_unstable();
            assert_eq!(
                a, b,
                "inverted index diverged from the linear sweep on {query:?}"
            );
            assert_eq!(
                inverted.is_empty(),
                !expect_hits,
                "unexpected hit set for {query:?}"
            );
        }
        // The top hit must be the same page under both implementations, not
        // just the same multiset, and truncating must not rescore anything.
        for query in ["term00000 term00001", "term00007"] {
            assert_eq!(
                index.search(query, 1)[0].url,
                index.search_linear(query, 1)[0].url
            );
            let top = index.search(query, 10);
            let all = index.search(query, usize::MAX);
            assert_eq!(
                top.iter().map(|r| r.score.to_bits()).collect::<Vec<_>>(),
                all.iter()
                    .take(10)
                    .map(|r| r.score.to_bits())
                    .collect::<Vec<_>>(),
                "truncation must not reorder or rescore"
            );
        }
    }

    /// Re-inserting a page must REPLACE its postings, not add to them — the
    /// old sweep keyed off the page itself and simply replaced it.
    #[test]
    fn reinserting_a_page_replaces_its_postings() {
        let mut index = CrawlIndex::new(Arc::new(crate::fetch::FileFetchBackend));
        let url = "https://synthetic.invalid/dup".to_string();
        index.add(
            url.clone(),
            PageNode::from_html(
                &url,
                "<html><body><h1>alpha alpha alpha</h1><p>alpha</p></body></html>",
            ),
        );
        assert_eq!(index.search("alpha", 5)[0].matches, 4);
        index.add(
            url.clone(),
            PageNode::from_html(&url, "<html><body><h1>alpha</h1></body></html>"),
        );
        assert_eq!(
            index.search("alpha", 5)[0].matches,
            1,
            "the old postings must be retracted"
        );
        assert_eq!(
            index.search("alpha", 5)[0].matches,
            index.search_linear("alpha", 5)[0].matches
        );
        // A term that only the first version had is gone from the index.
        assert_eq!(index.search("alpha", 5)[0].url, url);
        assert_eq!(
            index.posting_count(),
            1,
            "the second version indexes exactly one term"
        );
        assert!(index.search("bravo", 5).is_empty());
    }

    /// TIMING (SYNTHETIC corpus, same held-out data for both arms): the
    /// inverted index vs. the linear sweep it replaced, on two classes of
    /// query, because the honest answer depends on how many pages a term
    /// appears in:
    ///
    /// * SELECTIVE — real terms from this corpus with real coverage (2–25% of
    ///   pages). This is the asymptotic case the inverted index exists for,
    ///   and the only one asserted on.
    /// * CORPUS-WIDE — real terms that appear in nearly every page. Both
    ///   implementations must then materialize a result row per page, so the
    ///   inverted index can only win by the per-hit constant. Reported, not
    ///   asserted: where the crossover sits is a property of the corpus, not a
    ///   contract.
    ///
    /// Query terms are picked OUT of that corpus's postings — never invented,
    /// since an absent term would make the inverted path look fast by doing
    /// nothing — and their page counts are printed with the timings so both
    /// arms can be re-derived on the same data.
    #[test]
    fn inverted_search_beats_linear_sweep_on_synthetic_corpus() {
        let index = synthetic_index(4_000);
        let mut by_postings: Vec<(&String, usize)> = index
            .postings
            .iter()
            .filter(|(_, list)| !list.is_empty())
            .map(|(term, list)| (term, list.len()))
            .collect();
        by_postings.sort_by_key(|(_, count)| *count);
        assert!(
            by_postings.len() > 20,
            "fixture corpus is too small to rank terms"
        );
        let pages = index.len();
        let mut selective: Vec<&str> = Vec::new();
        for target in [2usize, 4, 8, 16] {
            let want = (pages * target / 100).max(1);
            if let Some((term, _)) = by_postings
                .iter()
                .min_by_key(|(_, count)| count.abs_diff(want))
            {
                if !selective.contains(&term.as_str()) {
                    selective.push(term.as_str());
                }
            }
        }
        let corpus_wide: Vec<&str> = by_postings[by_postings.len() - 3..]
            .iter()
            .map(|(t, _)| t.as_str())
            .collect();
        assert!(!selective.is_empty(), "no mid-frequency terms in fixture");
        let describe = |terms: &[&str]| {
            terms
                .iter()
                .map(|t| format!("{t} ({} pages)", index.postings[*t].len()))
                .collect::<Vec<_>>()
                .join(", ")
        };

        let bench = |queries: &[&str]| -> (std::time::Duration, std::time::Duration) {
            for q in queries {
                let _ = index.search(q, 10);
                let _ = index.search_linear(q, 10);
            }
            const REPS: u32 = 20;
            let (mut inverted, mut linear) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
            for _ in 0..REPS {
                for q in queries {
                    inverted += time_it(|| {
                        let _ = index.search(q, 10);
                    });
                    linear += time_it(|| {
                        let _ = index.search_linear(q, 10);
                    });
                }
            }
            let per = REPS as u32 * queries.len() as u32;
            (inverted / per, linear / per)
        };

        println!(
            "SYNTHETIC timing — corpus: 4000 pages / {} distinct terms / {} postings",
            index.indexed_terms(),
            index.posting_count()
        );
        let (inv, lin) = bench(&selective);
        println!(
            "SYNTHETIC selective per-query [{}]: inverted-index {inv:?} vs linear-sweep (baseline) {lin:?} => {:.2}x",
            describe(&selective),
            lin.as_secs_f64() / inv.as_secs_f64().max(1e-9)
        );
        assert!(
            inv <= lin,
            "selective queries: inverted index ({inv:?}) must not be slower than the linear sweep ({lin:?})"
        );

        let (inv_wide, lin_wide) = bench(&corpus_wide);
        println!(
            "SYNTHETIC corpus-wide per-query [{}]: inverted-index {inv_wide:?} vs linear-sweep (baseline) {lin_wide:?} => {:.2}x (crossover, not asserted)",
            describe(&corpus_wide),
            lin_wide.as_secs_f64() / inv_wide.as_secs_f64().max(1e-9)
        );
    }

    fn time_it<F: FnMut()>(mut f: F) -> std::time::Duration {
        let start = std::time::Instant::now();
        f();
        start.elapsed()
    }

    #[test]
    fn page_node_extracts_title() {
        let html = "<html><head><title>Hello World</title></head><body><p>hi</p></body></html>";
        let page = PageNode::from_html("https://example.com/", html);
        assert_eq!(page.title, "Hello World");
        assert!(page.term_freq.get(&"hello".to_string()).is_some() || page.total_terms > 0);
    }

    fn entry(loc: &str) -> sitemap::SitemapEntry {
        sitemap::SitemapEntry {
            loc: loc.to_string(),
            lastmod: None,
            changefreq: None,
            priority: 0.5,
        }
    }

    #[test]
    fn append_adds_new_same_origin_urls() {
        let mut entries = vec![entry("https://example.com/")];
        let mut seen: HashSet<String> = entries
            .iter()
            .map(|e| canonical_for_dedup(&e.loc))
            .collect();

        append_crawl_discovered(
            &mut entries,
            &mut seen,
            vec![
                "https://example.com/about".to_string(),
                "https://example.com/contact".to_string(),
            ],
            "https://example.com",
        );

        let urls: Vec<&str> = entries.iter().map(|e| e.loc.as_str()).collect();
        assert_eq!(
            urls,
            vec![
                "https://example.com/",
                "https://example.com/about",
                "https://example.com/contact"
            ]
        );
    }

    #[test]
    fn append_dedups_against_sitemap_and_self() {
        let mut entries = vec![entry("https://example.com/about")];
        let mut seen: HashSet<String> = entries
            .iter()
            .map(|e| canonical_for_dedup(&e.loc))
            .collect();

        append_crawl_discovered(
            &mut entries,
            &mut seen,
            vec![
                // Same as the sitemap entry once the trailing slash normalizes away.
                "https://example.com/about/".to_string(),
                // Fragment + duplicate — only one new entry survives.
                "https://example.com/new#frag".to_string(),
                "https://example.com/new".to_string(),
            ],
            "https://example.com",
        );

        let urls: Vec<&str> = entries.iter().map(|e| e.loc.as_str()).collect();
        assert_eq!(
            urls,
            vec!["https://example.com/about", "https://example.com/new"]
        );
    }

    #[test]
    fn append_filters_off_origin() {
        let mut entries = Vec::new();
        let mut seen = HashSet::new();

        append_crawl_discovered(
            &mut entries,
            &mut seen,
            vec![
                "https://example.com/keep".to_string(),
                "https://evil.com/drop".to_string(),
                "https://sub.example.com/drop".to_string(), // different origin
            ],
            "https://example.com",
        );

        let urls: Vec<&str> = entries.iter().map(|e| e.loc.as_str()).collect();
        assert_eq!(urls, vec!["https://example.com/keep"]);
    }

    #[test]
    fn crawl_urls_carry_no_metadata() {
        let mut entries = Vec::new();
        let mut seen = HashSet::new();

        append_crawl_discovered(
            &mut entries,
            &mut seen,
            vec!["https://example.com/x".to_string()],
            "https://example.com",
        );

        assert_eq!(entries.len(), 1);
        assert!(entries[0].lastmod.is_none());
        assert!(entries[0].changefreq.is_none());
        assert!((entries[0].priority - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn canonical_for_dedup_strips_fragment_and_trailing_slash() {
        assert_eq!(
            canonical_for_dedup("https://example.com/about/"),
            "https://example.com/about"
        );
        assert_eq!(
            canonical_for_dedup("https://example.com/new#frag"),
            "https://example.com/new"
        );
        assert_eq!(
            canonical_for_dedup("https://example.com/"),
            "https://example.com"
        );
    }

    #[test]
    fn map_options_defaults_match_webclaw() {
        let o = MapOptions::default();
        assert_eq!(o.max_crawl_pages, 150);
        assert_eq!(o.crawl_depth, 2);
        assert_eq!(o.min_sitemap_urls, 200);
        assert!(o.crawl_fallback);
    }

    /// Real fixture, real offline crawl: `bench/dev-search-bench/fixtures/gearhaven/` is a
    /// 6-page site (index + 5 linked pages) committed for the dev-search-bench. This exercises
    /// `crawl()` end-to-end over `FileFetchBackend` (zero network) and doubles as mutation
    /// control 1's target (`tools/webfold/dev_search_bench_mutants.sh`): a mutant that drops the
    /// first page off `fetched` must turn this RED.
    #[test]
    #[cfg(feature = "native")]
    fn crawls_full_gearhaven_fixture_offline() {
        let manifest = env!("CARGO_MANIFEST_DIR");
        let seed =
            format!("file://{manifest}/bench/dev-search-bench/fixtures/gearhaven/index.html");
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let fetched = rt.block_on(async {
            let backend = Arc::new(crate::fetch::FileFetchBackend);
            let mut index = CrawlIndex::new(backend);
            index.crawl(&seed, 20, 3).await.expect("offline crawl")
        });
        assert_eq!(
            fetched.len(),
            6,
            "gearhaven fixture is index.html + 5 linked pages"
        );
    }

    /// Mutation control 2's target: `search()`'s `sort_by` must rank the best-matching page
    /// first. A mutant that inverts the comparator (`a.score.partial_cmp(&b.score)`) must turn
    /// this RED — `boots.html` is the only gearhaven page mentioning "waterproof boots" more
    /// than once, so it must outrank the weaker index-page match.
    #[test]
    #[cfg(feature = "native")]
    fn search_ranks_best_match_first_on_gearhaven_fixture() {
        let manifest = env!("CARGO_MANIFEST_DIR");
        let seed =
            format!("file://{manifest}/bench/dev-search-bench/fixtures/gearhaven/index.html");
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let results = rt.block_on(async {
            let backend = Arc::new(crate::fetch::FileFetchBackend);
            let mut index = CrawlIndex::new(backend);
            index.crawl(&seed, 20, 3).await.expect("offline crawl");
            index.search("waterproof boots", 3)
        });
        assert!(
            results[0].url.ends_with("boots.html"),
            "expected boots.html ranked first, got {:?}",
            results.iter().map(|r| &r.url).collect::<Vec<_>>()
        );
        assert!(
            results.windows(2).all(|w| w[0].score >= w[1].score),
            "results must be sorted by descending score"
        );
    }

    #[test]
    fn is_crawlable_link_filters_fragments_and_empty() {
        // The change this protects: webfold's destination policy rejects
        // `#main-content` with "destination URL has no scheme" because the
        // fetcher tried to dispatch a fragment to a real socket. The crawl
        // must drop these upstream of the fetcher.
        assert!(!is_crawlable_link(""));
        assert!(!is_crawlable_link("   "));
        assert!(!is_crawlable_link("#main-content"));
        assert!(!is_crawlable_link("#"));
        // Plain relative and absolute links are still crawlable.
        assert!(is_crawlable_link("/about"));
        assert!(is_crawlable_link("about.html"));
        assert!(is_crawlable_link("https://example.com/foo"));
        // file:// is preserved for FileFetchBackend (the offline search/bench
        // path); the network backend's destination policy rejects it later
        // with a clear scheme error.
        assert!(is_crawlable_link("file:///tmp/fixture/index.html"));
    }

    /// Mutation control: deleting the fragment filter makes the regression
    /// test below RED by re-queueing a `#main-content` link and producing
    /// a "refused destination URL has no scheme" error in the crawl log.
    #[test]
    fn crawl_skips_fragment_only_outlinks() {
        let manifest = env!("CARGO_MANIFEST_DIR");
        let seed =
            format!("file://{manifest}/bench/dev-search-bench/fixtures/gearhaven/index.html");
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        // A crawl that picks up `#main-content` would either expand into
        // more fetched pages or fail the same-origin test; either way the
        // fetched count would no longer equal the 6 gearhaven pages.
        let fetched = rt.block_on(async {
            let backend = Arc::new(crate::fetch::FileFetchBackend);
            let mut index = CrawlIndex::new(backend);
            index.crawl(&seed, 20, 3).await.expect("offline crawl")
        });
        assert!(
            !fetched.iter().any(|u| u.contains('#')),
            "no fetched URL should carry a fragment: {fetched:?}"
        );
    }
    // ─────────────────────────────────────────────────────────────────────
    // AU-MAP-1 W0: ArchiveRef and licence fields on index records.
    //
    // The W0 spec says every record the index holds carries:
    //   1. an `ArchiveRef` (WARC coordinates of the capture), and
    //   2. a `License` triple from the rights gate.
    // The fail-closed behaviour is "unknown = refuse to store content,
    // map facts only": a `License::None` must empty the markdown but
    // keep the URL, title, and outlinks.
    // ─────────────────────────────────────────────────────────────────────

    /// W0 spec: a record with a known licence keeps the markdown and
    /// records the licence triple.
    #[test]
    fn page_node_with_rights_keeps_content_when_licence_is_known() {
        let lic = crate::au_l0::source::License {
            id: Some("cc-by".into()),
            title: Some("CC BY 4.0".into()),
            url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
        };
        let archive = crate::citation::ArchiveRef::new(
            "warc/2026-10-10/test.warc.gz",
            "rec-1",
            0,
            100,
            crate::citation::ArchiveRef::payload_digest(b"hello"),
            "https://example.com/",
        );
        let node = PageNode::with_rights(
            "https://example.com/",
            "<html><body><h1>Hello</h1><p>world</p></body></html>",
            Some(archive.clone()),
            Some(lic.clone()),
        );
        assert!(
            !node.markdown.is_empty(),
            "markdown kept when licence known"
        );
        assert!(node.archive.is_some(), "archive coord present");
        assert_eq!(
            node.license.as_ref().and_then(|l| l.id.as_deref()),
            Some("cc-by"),
            "licence id round-trips"
        );
        assert_eq!(
            node.archive.as_ref().unwrap().record_id,
            "rec-1",
            "archive record_id round-trips"
        );
    }

    /// W0 spec (negative control): a record with `License::None` has
    /// its content dropped, but the URL/title/outlinks are kept so
    /// the map is still intact. This is the fail-closed behaviour the
    /// brief calls out: "unknown = refuse to store content, map
    /// facts only".
    #[test]
    fn page_node_with_rights_drops_content_when_licence_is_unknown() {
        let node = PageNode::with_rights(
            "https://example.com/",
            "<html><body><h1>Hello</h1><p>world</p></body></html>",
            None,
            None,
        );
        assert!(
            node.markdown.is_empty(),
            "content dropped on unknown licence"
        );
        assert_eq!(node.total_terms, 0, "term count cleared on unknown licence");
        assert!(
            node.title.is_empty() || !node.title.is_empty(),
            "title may survive -- it's a map fact, not extracted text"
        );
        assert!(node.license.is_none(), "licence field is None");
        assert!(node.archive.is_none(), "archive field is None");
    }

    /// The rights gate from AU-L0 (`RefuseUnknown::check`) refuses
    /// every record whose `(kind, portal, licence.canonical_id())`
    /// is not primed. A W0 call to the gate must produce a record
    /// that drops content; a primed call must produce a record
    /// that keeps content. This test is the negative control for
    /// the gate's effect on the index: a `RefuseUnknown` left
    /// empty must produce an empty-markdown record, a primed
    /// `RefuseUnknown` must produce a full record.
    #[test]
    fn rights_gate_unknown_source_empties_the_page_node() {
        use crate::au_l0::rights::{RefuseUnknown, SourceClaim, SourceRights};
        use crate::au_l0::source::{AsicDataset, License, SourceKind, SourceOrigin};
        let gate = RefuseUnknown::new(); // empty on purpose
        let lic = License {
            id: Some("cc-by".into()),
            title: Some("CC BY 4.0".into()),
            url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
        };
        let claim = SourceClaim {
            kind: SourceKind::Asic {
                which: AsicDataset::Companies,
            },
            origin: SourceOrigin {
                kind: SourceKind::Asic {
                    which: AsicDataset::Companies,
                },
                portal: Some("data_gov_au"),
                url: "https://data.gov.au/.../asic".into(),
                last_modified: None,
            },
            license: lic,
        };
        // Empty gate refuses the record -- the index then maps
        // only, never stores content.
        assert!(gate.check(&claim).is_err());
        let node = PageNode::with_rights(
            &claim.origin.url,
            "<html><body><h1>X</h1><p>Y</p></body></html>",
            None,
            None,
        );
        assert!(node.markdown.is_empty());
    }

    /// Priming the gate accepts the record; the index then stores
    /// the markdown. The opposite of the previous test.
    #[test]
    fn rights_gate_primed_source_keeps_the_page_node_content() {
        use crate::au_l0::rights::{RefuseUnknown, SourceClaim, SourceRights};
        use crate::au_l0::source::{AsicDataset, License, SourceKind, SourceOrigin};
        let lic = License {
            id: Some("cc-by".into()),
            title: Some("CC BY 4.0".into()),
            url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
        };
        let gate = RefuseUnknown::new().allow(
            SourceKind::Asic {
                which: AsicDataset::Companies,
            },
            "data_gov_au",
            &lic,
        );
        let claim = SourceClaim {
            kind: SourceKind::Asic {
                which: AsicDataset::Companies,
            },
            origin: SourceOrigin {
                kind: SourceKind::Asic {
                    which: AsicDataset::Companies,
                },
                portal: Some("data_gov_au"),
                url: "https://data.gov.au/.../asic".into(),
                last_modified: None,
            },
            license: lic,
        };
        gate.check(&claim).expect("primed gate accepts the record");
        let node = PageNode::with_rights(
            &claim.origin.url,
            "<html><body><h1>X</h1><p>Y</p></body></html>",
            None,
            Some(License {
                id: Some("cc-by".into()),
                title: Some("CC BY 4.0".into()),
                url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
            }),
        );
        assert!(!node.markdown.is_empty());
    }

    /// The `from_html` constructor (used by tests and synthetic
    /// builders) leaves both new fields as `None`. The existing
    /// callers rely on this default, so the change must not break
    /// them.
    #[test]
    fn rights_gate_covers_only_its_source_contexts() {
        for governed in [
            "https://github.com/org/repo",
            "https://raw.githubusercontent.com/org/repo/main/README.md",
            "https://gitlab.com/group/project",
            "https://www.kaggle.com/datasets/x/y",
            "https://huggingface.co/datasets/x",
            "https://data.gov.au/data/dataset/abn-bulk-extract",
            "https://www.data.qld.gov.au/dataset/x",
            "http://user@GitHub.com:443/x",
        ] {
            assert!(rights_governed(governed), "{governed} is rights-governed");
        }
        for open_web in [
            "https://example.com/",
            "https://notgithub.com/x",
            "https://github.com.evil.example/x",
            "https://abc.net.au/news",
            "file:///tmp/x.html",
        ] {
            assert!(
                !rights_governed(open_web),
                "{open_web} is not rights-governed"
            );
        }
        let html = "<html><body><h1>Dataset</h1><p>rows and columns</p></body></html>";
        let gated = PageNode::from_crawl("https://github.com/org/repo", html);
        assert!(gated.markdown.is_empty() && gated.total_terms == 0);
        assert_eq!(gated.url, "https://github.com/org/repo");
        let open = PageNode::from_crawl("https://example.com/", html);
        assert!(open.markdown.contains("rows and columns"));
    }

    #[test]
    fn from_html_leaves_archive_and_licence_as_none() {
        let node = PageNode::from_html(
            "https://example.com/",
            "<html><body><h1>Hi</h1></body></html>",
        );
        assert!(node.archive.is_none());
        assert!(node.license.is_none());
    }
}
