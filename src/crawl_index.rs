//! webfold crawl index — a local web graph built on webfold's own browser.
//!
//! The web is a primitive: nodes are pages, edges are links (HashTrinity's 4th face).
//! The crawl certifies the graph once (streaming law); search is an O(1) B/U collapse
//! over the index, never a cold upstream re-scan.

use crate::fetch::{FetchBackend, FetchOptions};
use crate::{links, render, resolve, to_blocks};
use std::sync::Arc;

/// One page in the local web graph.
#[derive(Clone, Debug)]
pub struct PageNode {
    pub url: String,
    pub title: String,
    pub markdown: String,
    /// Term frequencies — the B/U accumulator face (merge_BU = +).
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

    /// Discover URLs from `seed` without storing full page content. Returns up to
    /// `max_pages` URLs found by BFS over same-origin links.
    pub async fn map(&mut self, seed: &str, max_pages: usize) -> Result<Vec<String>, String> {
        let origin = origin_of(seed);
        let mut queue = vec![seed.to_string()];
        let mut discovered = Vec::new();

        while let Some(url) = queue.pop() {
            if discovered.len() >= max_pages {
                break;
            }
            if self.seen.has(&url) {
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

            let blocks = to_blocks(&html, &url);
            let outlinks: Vec<String> = links(&blocks)
                .into_iter()
                .filter(|l| same_origin(&origin, l))
                .map(|l| normalize_url(&url, &l))
                .collect();

            discovered.push(url.clone());
            for link in outlinks {
                if !self.seen.has(&link) && !queue.contains(&link) {
                    queue.push(link);
                }
            }
        }

        Ok(discovered)
    }

    /// Search the local index for `query`, returning the top `n` results by B/U score.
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
            // B/U score = boundary matches over total terms (the bulk ratio).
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

/// Origin of a URL (scheme + host).
fn origin_of(url: &str) -> String {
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
}
