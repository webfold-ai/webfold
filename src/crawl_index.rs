//! webfold crawl index — a local web graph built on webfold's own browser.
//!
//! The web is a primitive: nodes are pages, edges are links (HashTrinity's 4th face).
//! The crawl indexes the graph once; search is an O(1) keyword index lookup
//! over the index, never a cold upstream re-scan.

use crate::fetch::{FetchBackend, FetchOptions};
use crate::sitemap;
use crate::{links, render, resolve, to_blocks};
use std::collections::HashSet;
use std::sync::Arc;

/// One page in the local web graph.
#[derive(Clone, Debug)]
pub struct PageNode {
    pub url: String,
    pub title: String,
    pub markdown: String,
    /// Term frequencies — frequency counter table.
    pub term_freq: hashtrinity::Table<String, u32>,
    /// Total terms in the page — the undifferentiated drag U.
    pub total_terms: u64,
}

impl PageNode {
    /// Build a page node from raw HTML and its URL.
    pub fn from_html(url: &str, html: &str) -> Self {
        let blocks = to_blocks(html, url);
        let (markdown, _, _) = render(&blocks, None, 1);
        let title = extract_title(html, &markdown);
        let mut term_freq = hashtrinity::Table::new();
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
        }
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
    pages: hashtrinity::Table<String, PageNode>,
    /// Adjacency list — the 4th face (graph, loop-merge `++`).
    adj: hashtrinity::Table<String, Vec<String>>,
    /// Seen URLs — the NB face (Set).
    seen: hashtrinity::Table<String, bool>,
}

impl<B: FetchBackend + ?Sized> CrawlIndex<B> {
    pub fn new(backend: Arc<B>) -> Self {
        Self {
            backend,
            pages: hashtrinity::Table::new(),
            adj: hashtrinity::Table::new(),
            seen: hashtrinity::Table::new(),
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
                .filter(|l| same_origin(&origin, l))
                .map(|l| normalize_url(&url, &l))
                .collect();
            outlinks.sort();
            outlinks.dedup();

            let page = PageNode::from_html(&url, &html);
            self.pages.put(url.clone(), page);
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
                let abs = normalize_url(&url, &link);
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
    pub fn search(&self, query: &str, n: usize) -> Vec<SearchResult> {
        let qterms: Vec<String> = tokenize(query).collect();
        if qterms.is_empty() {
            return Vec::new();
        }

        let mut results: Vec<SearchResult> = Vec::new();
        // Iterate over all pages. In the streaming-law form this is a parallel sweep
        // over the node HMap; the sequential version is the same collapse.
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
            // Relevance score = boundary matches over total terms.
            // Add a small prior so very short pages don't dominate.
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

    /// Add a page to the index (B face — Map replace).
    pub fn add(&mut self, url: String, page: PageNode) {
        self.pages.put(url, page);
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
}
