//! News crawling — the webfold-native equivalent of commoncrawl/news-crawl's DAG.
//!
//! Upstream (StormCrawler) shape: `seeds/feeds.txt → FileSpout → PreFilterBolt →
//! URLPartitionerBolt → FetcherBolt → {NewsSiteMapParserBolt, FeedParserBolt} →
//! WARCHdfsBolt (+ OpenSearch status index)`. That pipeline needs a JVM, Storm,
//! and OpenSearch. This module is the single-process webfold equivalent:
//!
//! ```text
//! seeds (feed/sitemap URLs)
//!   → fetch seed → detect RSS 2.0 | Atom | sitemap | news-sitemap
//!   → extract article links → frontier (status memory, dedupe, per-host politeness)
//!   → fetch article → WARC response record (out/news-<ts>.warc[.gz])
//!   → summary (discovered / fetched / failed / bytes)
//! ```
//!
//! The OUTPUT is the same contract news-crawl ships: WARC files of fetched
//! article responses — feedable to `webfold scrape`, the CDX index, and the
//! corpusforge pipeline. webfold doesn't just RECEIVE CC-NEWS WARCs; it can
//! PRODUCE this workload class itself.
//!
//! No new dependencies: RSS/Atom/sitemaps are extracted with delimited scans
//! (`<item><link>`, `<entry><link href>`, `<url><loc>`, `<loc>`), which is
//! deliberately conservative — a feed that defeats these scans is malformed
//! beyond the formats' cores. The status index is a process-local frontier
//! (serialized to JSON on drop when `--state` is given) — crawler memory, not
//! a storage service.

//! IDENTITY: the news-crawl fetch path is WEBFOLD, not a browser. No stealth
//! profile is enabled (`StealthConfig::new()` = empty presence set → no
//! `sec-ch-ua`/"Chromium" headers), and the UA is honest:
//! `webfold-news-crawl/<version>`. When an article page needs JS, the route is
//! webfold's OWN engine (`crate::engine`: universalLift(js) → Term → fold →
//! residual on the substrate — no V8, no wasmtime, no Chromium), never CDP or
//! a driven browser.
//!
//! Terminology guard: "chrome" in this module's docs = the B/U split's
//! shared-template face (nav/header/footer — the U face), the thing the
//! per-host template folds ONCE so later pages are O(1). It is not the
//! browser.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

#[cfg(test)]
use crate::fetch::FetchResponse;
use crate::fetch::{FetchBackend, FetchOptions};
use crate::warc::{WarcMeta, WarcRecord, WarcRequest, WarcWriter};

// ── Feed / sitemap discovery ──────────────────────────────────────────────

/// One discovered article link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArticleLink {
    pub url: String,
    /// Where it came from — the seed URL (feed or sitemap).
    pub source: String,
}

/// Detect the seed kind from content sniffing (RSS / Atom / sitemap family).
pub fn detect_seed_kind(body: &str) -> SeedKind {
    let b = body.to_ascii_lowercase();
    if b.contains("<rss") && b.contains("<item") {
        SeedKind::Rss
    } else if b.contains("<feed") && b.contains("<entry") {
        SeedKind::Atom
    } else if b.contains("<sitemapindex") {
        SeedKind::SitemapIndex
    } else if b.contains("<urlset") {
        // Google News sitemaps are urlsets with <news:news> extensions —
        // same `<url><loc>` core, so one parser serves both.
        SeedKind::Sitemap
    } else {
        SeedKind::Unknown
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedKind {
    Rss,
    Atom,
    SitemapIndex,
    Sitemap,
    Unknown,
}

/// Parse an RSS 2.0 feed → article links (`<item><link>text</link></item>`).
pub fn parse_rss(body: &str, source: &str) -> Vec<ArticleLink> {
    let mut out = Vec::new();
    for item in split_blocks(body, "<item", "</item>") {
        if let Some(link) = tag_text(&item, "link").or_else(|| tag_text(&item, "guid")) {
            let url = link.trim().to_string();
            if is_http_url(&url) {
                out.push(ArticleLink {
                    url,
                    source: source.to_string(),
                });
            }
        }
    }
    out
}

/// Parse an Atom feed → article links (`<entry><link href="…"/>`).
pub fn parse_atom(body: &str, source: &str) -> Vec<ArticleLink> {
    let mut out = Vec::new();
    for entry in split_blocks(body, "<entry", "</entry>") {
        if let Some(href) = attr_of_tag(&entry, "link", "href") {
            let url = href.trim().to_string();
            if is_http_url(&url) {
                out.push(ArticleLink {
                    url,
                    source: source.to_string(),
                });
            }
        }
    }
    out
}

/// Parse a sitemap / news-sitemap / sitemap-index → URLs (`<url><loc>` and
/// `<sitemap><loc>` both).
pub fn parse_sitemap(body: &str, source: &str) -> Vec<ArticleLink> {
    let mut out = Vec::new();
    for block in split_blocks(body, "<url", "</url>")
        .into_iter()
        .chain(split_blocks(body, "<sitemap", "</sitemap>"))
    {
        if let Some(loc) = tag_text(&block, "loc") {
            let url = loc.trim().to_string();
            if is_http_url(&url) {
                out.push(ArticleLink {
                    url,
                    source: source.to_string(),
                });
            }
        }
    }
    out
}

/// Discover article links from any seed body (sniffs the kind first).
pub fn discover(body: &str, source: &str) -> Vec<ArticleLink> {
    match detect_seed_kind(body) {
        SeedKind::Rss => parse_rss(body, source),
        SeedKind::Atom => parse_atom(body, source),
        SeedKind::Sitemap | SeedKind::SitemapIndex => parse_sitemap(body, source),
        SeedKind::Unknown => Vec::new(),
    }
}

// ── delimited-scan helpers (no XML dependency) ────────────────────────────

fn split_blocks<'a>(s: &'a str, open: &str, close: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find(open) {
        let after = &rest[i..];
        match after.find(close) {
            Some(j) => {
                out.push(&after[..j + close.len()]);
                rest = &after[j + close.len()..];
            }
            None => break,
        }
    }
    out
}

fn tag_text(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let i = block.find(&open)?;
    let after_open = &block[i..];
    let gt = after_open.find('>')?;
    let after_gt = &after_open[gt + 1..];
    let close = format!("</{tag}>");
    let j = after_gt.find(&close)?;
    Some(unescape_xml(after_gt[..j].trim()))
}

fn attr_of_tag(block: &str, tag: &str, attr: &str) -> Option<String> {
    let open = format!("<{tag}");
    let i = block.find(&open)?;
    let after_open = &block[i..];
    let end = after_open.find('>')?;
    let tag_src = &after_open[..end];
    let needle = format!("{attr}=");
    let a = tag_src.find(&needle)?;
    let rest = &tag_src[a + needle.len()..];
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let rest = &rest[1..];
    let j = rest.find(quote)?;
    Some(unescape_xml(&rest[..j]))
}

fn unescape_xml(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
}

fn is_http_url(s: &str) -> bool {
    s.starts_with("http://") || s.starts_with("https://")
}

// ── Frontier: crawler memory (status + dedupe + politeness) ──────────────

/// URL status — the news-crawl status-index states, process-local.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlState {
    Discovered,
    Fetched,
    Failed,
}

/// The frontier: seen-URL memory + pending queue + per-host politeness.
#[derive(Debug, Default)]
pub struct Frontier {
    seen: HashSet<String>,
    pub queue: std::collections::VecDeque<ArticleLink>,
    pub states: HashMap<String, UrlState>,
    per_host_last: HashMap<String, Instant>,
}

impl Frontier {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a link if never seen. Returns true when newly queued.
    pub fn push(&mut self, link: ArticleLink) -> bool {
        if self.seen.insert(link.url.clone()) {
            self.states.insert(link.url.clone(), UrlState::Discovered);
            self.queue.push_back(link);
            true
        } else {
            false
        }
    }

    /// Pop the next article whose host politeness window has elapsed.
    /// Returns `(link, wait_needed)` — when `wait_needed` is Some, sleep it
    /// before retrying the pop.
    pub fn pop(&mut self, min_host_delay: Duration) -> (Option<ArticleLink>, Option<Duration>) {
        let n = self.queue.len();
        for _ in 0..n {
            let link = match self.queue.pop_front() {
                Some(l) => l,
                None => break,
            };
            let host = host_of(&link.url);
            let now = Instant::now();
            if let Some(last) = self.per_host_last.get(&host) {
                let elapsed = now.duration_since(*last);
                if elapsed < min_host_delay {
                    // not polite yet — requeue and report the wait
                    self.queue.push_back(link.clone());
                    return (None, Some(min_host_delay - elapsed));
                }
            }
            self.per_host_last.insert(host, now);
            return (Some(link), None);
        }
        (None, None)
    }

    pub fn mark(&mut self, url: &str, state: UrlState) {
        self.states.insert(url.to_string(), state);
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

pub fn host_of(url: &str) -> String {
    let after_scheme = url.split("://").nth(1).unwrap_or(url);
    let host = after_scheme.split('/').next().unwrap_or(after_scheme);
    host.split('@').next_back().unwrap_or(host).to_string()
}

// ── The crawl driver ──────────────────────────────────────────────────────

/// Run summary — the news-crawl counters.
#[derive(Debug, Default, Clone)]
pub struct CrawlSummary {
    pub seeds: usize,
    pub discovered: usize,
    pub fetched: usize,
    pub unchanged: usize,
    pub failed: usize,
    pub warc_bytes: u64,
    /// O(1) extraction: ms spent on the template-certified content GETs
    /// (chrome dropped against the per-host template folded from the host's
    /// first page), after the fold.
    pub template_extract_ms: f64,
    /// Article URLs whose static body was JS-gated (near-empty content) —
    /// the CLI routes these through webfold's OWN engine (lift/fold, no
    /// Chromium) after the concurrent phase.
    pub js_gated: Vec<String>,
}

/// Revalidation state — validators from the previous run (url -> ETag /
/// Last-Modified). Persisted next to the WARC so re-crawls pay only for
/// CHANGED pages: conditional GETs come back 304 with no body.
#[derive(Debug, Default)]
pub struct Validators {
    pub map: std::collections::HashMap<String, (String, String)>,
}

impl Validators {
    pub fn load(path: &std::path::Path) -> Self {
        let mut map = std::collections::HashMap::new();
        if let Ok(s) = std::fs::read_to_string(path) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                if let Some(obj) = v.as_object() {
                    for (url, e) in obj {
                        map.insert(
                            url.clone(),
                            (
                                e["etag"].as_str().unwrap_or_default().to_string(),
                                e["lm"].as_str().unwrap_or_default().to_string(),
                            ),
                        );
                    }
                }
            }
        }
        Self { map }
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        let mut obj = serde_json::Map::new();
        for (url, (etag, lm)) in &self.map {
            obj.insert(url.clone(), serde_json::json!({ "etag": etag, "lm": lm }));
        }
        std::fs::write(path, serde_json::to_string(&obj)?)?;
        Ok(())
    }
}

/// Crawl news seeds concurrently on the pooled-fetcher path:
/// concurrent seed discovery -> bounded-concurrency article fetches
/// (per-host politeness delegated to the fetcher's built-in
/// `rate_limit_ms` + robots.txt) -> WARC response records AND
/// superdocuments `Record`s (the B/U content split locked in at ingest,
/// not re-derived later). Output: `<out>` WARC + `<out>.jsonl` records.
pub async fn crawl(
    backend: std::sync::Arc<dyn FetchBackend>,
    seeds: &[String],
    out_path: &std::path::Path,
    max_pages: usize,
    concurrency: usize,
    rate_limit_ms: u64,
) -> std::io::Result<CrawlSummary> {
    let mut summary = CrawlSummary {
        seeds: seeds.len(),
        ..Default::default()
    };
    let mut frontier = Frontier::new();
    let opts = FetchOptions {
        user_agent: Some(format!("webfold-news-crawl/{}", env!("CARGO_PKG_VERSION"))),
        rate_limit_ms,
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms: 30_000,
        ..Default::default()
    };

    // Phase 1 — discovery: fetch the seeds concurrently (few URLs, but no
    // reason to serialize).
    let mut seed_futs = Vec::new();
    for seed in seeds {
        let backend = backend.clone();
        let opts = opts.clone();
        let seed = seed.clone();
        seed_futs.push(async move { backend.fetch(&seed, &opts).await.map(|r| (seed, r)) });
    }
    let mut seed_results = Vec::with_capacity(seed_futs.len());
    for f in seed_futs {
        seed_results.push(f.await);
    }
    for res in seed_results {
        match res {
            Ok((seed, resp)) if resp.status == 200 => {
                let body = String::from_utf8_lossy(&resp.body).to_string();
                for link in discover(&body, &seed) {
                    if frontier.push(link) {
                        summary.discovered += 1;
                    }
                }
            }
            _ => summary.failed += 1,
        }
    }

    // Phase 2 — articles: bounded-concurrency CONDITIONAL fetches. Each URL
    // carries its stored validators (If-None-Match / If-Modified-Since) — a
    // re-crawl pays only for pages that CHANGED (304 = no body, ~free).
    // Per-host politeness is the fetcher's own per-domain gate, so we take
    // completion order under the semaphore.
    let state_path = out_path.with_extension("state.json");
    let mut validators = Validators::load(&state_path);
    let urls: Vec<String> = (0..max_pages)
        .filter_map(|_| frontier.pop(Duration::ZERO).0.map(|l| l.url))
        .collect();
    let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(concurrency.max(1)));
    let mut handles = Vec::with_capacity(urls.len());
    for url in urls {
        let permit = sem.clone().acquire_owned().await.unwrap();
        let backend = backend.clone();
        let mut opts = opts.clone();
        if let Some((etag, lm)) = validators.map.get(&url) {
            let mut cond = Vec::new();
            if !etag.is_empty() {
                cond.push(("If-None-Match".to_string(), etag.clone()));
            }
            if !lm.is_empty() {
                cond.push(("If-Modified-Since".to_string(), lm.clone()));
            }
            if !cond.is_empty() {
                opts.extra_headers = Some(cond);
            }
        }
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            (url.clone(), backend.fetch(&url, &opts).await)
        }));
    }

    let mut w = WarcWriter::new(out_path)?;
    let parser_version: &'static str =
        Box::leak(format!("news-crawl/{}", env!("CARGO_PKG_VERSION")).into_boxed_str());
    use std::io::Write as _;
    let jsonl_path = out_path.with_extension("jsonl");
    let mut jsonl = std::io::BufWriter::new(std::fs::File::create(&jsonl_path)?);

    // Per-host templates: the chrome cone is folded ONCE from the host's
    // first page; every later page of that host is an O(1) content GET
    // against the certified template.
    let mut host_templates: std::collections::HashMap<String, crate::html_extract::Template> =
        std::collections::HashMap::new();
    let extract_t0 = std::time::Instant::now();

    for h in handles {
        let (url, res) = match h.await {
            Ok(pair) => pair,
            Err(_) => {
                summary.failed += 1;
                continue;
            }
        };
        let resp = match res {
            Ok(r) if r.status == 304 => {
                // unchanged since the last crawl — validator hit, no body
                frontier.mark(&url, UrlState::Fetched);
                summary.unchanged += 1;
                continue;
            }
            Ok(r) if r.status == 200 => r,
            _ => {
                frontier.mark(&url, UrlState::Failed);
                summary.failed += 1;
                continue;
            }
        };
        // capture validators for the next run
        let mut etag = String::new();
        let mut lm = String::new();
        for (k, v) in &resp.headers {
            if k.eq_ignore_ascii_case("etag") {
                etag = v.clone();
            } else if k.eq_ignore_ascii_case("last-modified") {
                lm = v.clone();
            }
        }
        if !etag.is_empty() || !lm.is_empty() {
            validators.map.insert(url.clone(), (etag, lm));
        }
        let mut meta = WarcMeta::from_options(&opts);
        meta.parser_version = parser_version;
        let rec = WarcRecord {
            response: &resp,
            target_uri: &url,
            meta: &meta,
        };
        let request = WarcRequest::from_options(&url, &opts);
        w.write_exchange(&rec, Some(&request))?;
        summary.warc_bytes += resp.body.len() as u64;
        frontier.mark(&url, UrlState::Fetched);
        summary.fetched += 1;
        // B/U locked in at ingest — O(1) per page after the host's first.
        // Page 1 of a host is the CERTIFICATION SOURCE: it renders
        // templateless and folds the chrome cone. Every later page of that
        // host drops the chrome by the O(1) GET against the folded template.
        // (Folding from page 1 then rendering page 1 against it marks all of
        // its blocks shared — empty output. Certification ≠ consumption.)
        let html = String::from_utf8_lossy(&resp.body);
        let blocks = crate::to_blocks(&html, &url);
        let host = host_of(&url);
        let _is_certifier = !host_templates.contains_key(&host);
        let (md, _) = {
            match host_templates.get_mut(&host) {
                Some(tmpl) => {
                    let (md, _, _) = crate::html_extract::render(&blocks, Some(tmpl), 1);
                    (md, false)
                }
                None => {
                    let (md, _, _) = crate::html_extract::render(&blocks, None, 1);
                    let mut t = crate::html_extract::Template::new();
                    t.fold(&blocks);
                    host_templates.insert(host, t);
                    (md, true)
                }
            }
        };
        let title = blocks
            .iter()
            .find_map(|b| b.md.strip_prefix("# ").map(str::to_string))
            .unwrap_or_default();
        if md.len() < 200 {
            // near-empty static body — the page is JS-gated; the CLI's
            // engine fallback (webfold's own lift/fold engine) takes it.
            summary.js_gated.push(url.clone());
        }
        let record = crate::record::Record {
            id: format!("news-{:016x}", fnv64(&url)),
            url: url.clone(),
            title,
            text: md,
            source: "news-crawl".to_string(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            metadata: vec![("warc".to_string(), out_path.display().to_string())],
        };
        serde_json::to_writer(
            &mut jsonl,
            &serde_json::json!({
                "id": record.id,
                "url": record.url,
                "title": record.title,
                "text": record.text,
                "source": record.source,
                "timestamp": record.timestamp,
                "metadata": record.metadata,
            }),
        )?;
        jsonl.write_all(b"\n")?;
    }
    w.finish()?;
    jsonl.flush()?;
    summary.template_extract_ms = extract_t0.elapsed().as_secs_f64() * 1000.0;
    validators.save(&state_path)?;
    Ok(summary)
}

fn fnv64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    const RSS: &str = r#"<?xml version="1.0"?><rss version="2.0"><channel>
        <title>Example News</title>
        <item><title>A</title><link>https://news.example.com/a</link></item>
        <item><title>B</title><link>https://news.example.com/b</link></item>
        <item><title>no-link item</title><description>x</description></item>
        </channel></rss>"#;

    const ATOM: &str = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom">
        <title>Example</title>
        <entry><title>C</title><link href="https://news.example.com/c"/><summary>s</summary></entry>
        <entry><title>D</title><link rel="alternate" href="https://news.example.com/d"/></entry>
        </feed>"#;

    const NEWS_SITEMAP: &str = r#"<?xml version="1.0"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
        <url><loc>https://news.example.com/e</loc><news:news><news:publication_date>2026-09-30</news:publication_date></news:news></url>
        <url><loc>https://news.example.com/f</loc></url>
        </urlset>"#;

    #[test]
    fn rss_items_become_links() {
        let links = parse_rss(RSS, "seed");
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].url, "https://news.example.com/a");
    }

    #[test]
    fn atom_entries_become_links() {
        let links = parse_atom(ATOM, "seed");
        assert_eq!(links.len(), 2);
        assert_eq!(links[1].url, "https://news.example.com/d");
    }

    #[test]
    fn sitemap_locs_become_links() {
        let links = parse_sitemap(NEWS_SITEMAP, "seed");
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].url, "https://news.example.com/e");
    }

    #[test]
    fn discovery_sniffs_each_kind() {
        assert_eq!(discover(RSS, "s").len(), 2);
        assert_eq!(discover(ATOM, "s").len(), 2);
        assert_eq!(discover(NEWS_SITEMAP, "s").len(), 2);
        assert!(discover("not xml at all", "s").is_empty());
    }

    #[test]
    fn frontier_dedupes_and_tracks_status() {
        let mut f = Frontier::new();
        let l = ArticleLink {
            url: "https://x/a".into(),
            source: "s".into(),
        };
        assert!(f.push(l.clone()));
        assert!(!f.push(l.clone()));
        assert_eq!(f.len(), 1);
        let (got, _) = f.pop(Duration::ZERO);
        assert_eq!(got.unwrap().url, "https://x/a");
        f.mark("https://x/a", UrlState::Fetched);
        assert_eq!(f.states["https://x/a"], UrlState::Fetched);
    }

    #[test]
    fn politeness_defers_same_host() {
        let mut f = Frontier::new();
        for u in ["https://x/1", "https://x/2"] {
            f.push(ArticleLink {
                url: u.into(),
                source: "s".into(),
            });
        }
        let (first, _) = f.pop(Duration::from_millis(10_000));
        assert!(first.is_some());
        // same host within the window → deferred, not served
        let (second, wait) = f.pop(Duration::from_millis(10_000));
        assert!(second.is_none());
        assert!(wait.is_some());
    }

    #[test]
    fn end_to_end_offline_warc_and_bu_records() {
        // The full DAG with a canned fetcher: seed feed → 2 articles →
        // WARC + B/U records (title/text locked in at ingest).
        struct Canned;
        impl FetchBackend for Canned {
            fn fetch<'a>(
                &'a self,
                url: &'a str,
                _options: &'a FetchOptions,
            ) -> std::pin::Pin<
                Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>,
            > {
                Box::pin(async move {
                    let body = if url.ends_with("/feed") {
                        RSS.as_bytes().to_vec()
                    } else {
                        format!(
                            "<html><head><title>t</title></head><body><article>story body for {url}</article></body></html>"
                        )
                        .into_bytes()
                    };
                    Ok(FetchResponse {
                        status: 200,
                        headers: vec![],
                        body,
                    })
                })
            }
        }
        let dir = std::env::temp_dir().join(format!("webfold-news-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("news-test.warc");
        let rt = tokio::runtime::Runtime::new().unwrap();
        let summary = rt
            .block_on(crawl(
                std::sync::Arc::new(Canned),
                &["https://news.example.com/feed".to_string()],
                &out,
                10,
                4,
                0,
            ))
            .unwrap();
        assert_eq!(summary.discovered, 2);
        assert_eq!(summary.fetched, 2);
        assert!(summary.warc_bytes > 0);
        let raw = std::fs::read(&out).unwrap();
        let text = String::from_utf8_lossy(&raw);
        assert!(text.contains("WARC/1.1\r\n"), "WARC magic");
        // full HTTP exchanges: a linked request + response pair per page, status line stored
        assert_eq!(text.matches("WARC-Type: response\r\n").count(), 2);
        assert_eq!(text.matches("WARC-Type: request\r\n").count(), 2);
        assert!(text.contains("Content-Type: application/http; msgtype=response\r\n"));
        assert!(
            text.contains("HTTP/1.1 200 OK\r\n"),
            "status line stored in the WARC"
        );
        assert!(text.contains("news.example.com/a"), "target URI present");
        // the B/U records: title + text extracted AT crawl time
        let jsonl = std::fs::read_to_string(out.with_extension("jsonl")).unwrap();
        let recs: Vec<serde_json::Value> = jsonl
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(recs.len(), 2);
        assert!(recs[0]["text"].as_str().unwrap().contains("story body"));
        assert_eq!(recs[0]["source"], "news-crawl");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
