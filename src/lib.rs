//! webfold — platform-agnostic web extraction.
//!
//! Core extraction (`to_blocks`/`render`) is pure string ops — works on any
//! platform: macOS, Linux, Windows, Cloudflare Workers, WASM.
//!
//! Native fetch (tokio + rustls) is feature-gated behind `native` (default on).
//! Build with `--no-default-features` for WASM/Workers — the `Webfold` struct
//! accepts any `FetchBackend` implementation.

#![allow(
    dead_code,
    unused_variables,
    unused_assignments,
    unused_imports,
    unreachable_patterns,
    clippy::all
)]

pub mod a11y;
#[cfg(feature = "native")]
pub mod cdp;
pub mod crawl_index;
pub mod css;
pub mod dns;
#[cfg(feature = "native")]
pub mod document;
pub mod dom;
#[cfg(feature = "native")]
pub mod engine;
pub mod fetch;
pub mod fold;
#[cfg(feature = "native")]
pub mod headless;
pub mod layout;
pub mod lift;
#[cfg(feature = "native")]
pub mod llm;
#[cfg(feature = "native")]
pub mod metrics; // Prometheus counters/gauges/histograms — used by src/bin/flaresolverr.rs
pub mod node_signature;
pub mod pii;
#[cfg(feature = "native")]
pub mod proxy;
pub mod record;
pub mod render;
#[cfg(feature = "native")]
pub mod router; // minimal HTTP/1.1 Router/serve — used by src/bin/flaresolverr.rs
#[cfg(feature = "native")]
pub mod serp;
pub mod social;
pub mod stealth;
pub mod substrate;
#[cfg(feature = "native")]
pub mod summarize;
pub mod syscall;
/// AI-tell detector — the 35 "signs of AI writing" (Wikipedia's list, the source of
/// `blader/humanizer`) as a deterministic one-pass scanner. The third text-quality
/// face beside [`crate::pii`] and `density`: pii redacts, density compresses,
/// tells measures.
pub mod tells;
pub mod wasm;
#[cfg(feature = "native")]
pub mod workflow;

pub mod batch; // parallel multi-URL scrape
pub mod brand; // brand asset extraction
pub mod diff; // Record snapshot comparison
#[cfg(feature = "native")]
pub mod extract; // LLM → structured JSON + summarize
pub mod jobs; // one fetch, many pluggable checks (seo/tells/pii/brand), one-shot or recurring
#[cfg(feature = "native")]
pub mod mcp; // MCP server + tools
#[cfg(feature = "native")]
pub mod scanner; // GitHub product-basis scanner: fingerprint packs -> evidence -> scores
pub mod scrape_options; // GTM scrape options: formats, selectors, plain_text
pub mod security_headers; // security-header presence checks (HSTS/CSP/X-Frame-Options/etc)
pub mod seo; // SEO analysis
pub mod sitemap; // sitemap.xml discovery + URL enumeration
pub mod ssl_chain; // TLS certificate chain inspection (real verify via rustls, DER metadata reader)
#[cfg(feature = "native")]
pub mod streaming_crawl;
pub mod tech_stack; // CMS/framework/analytics/CDN fingerprinting from HTML + headers
pub mod watch; // change/price watching over Record snapshots
pub mod whois; // WHOIS lookup via IANA referral (registrar/dates/nameservers, best-effort)

pub use crate::scrape_options::{OutputFormat, ScrapeOptions};
pub use crate::stealth::{
    classify_response, detect_challenge, is_challenge_page, BlockClassification, ChallengeType,
};
pub use fetch::{FetchBackend, FetchOptions, FetchResponse};
pub use record::{Record, Source, WebSource};
#[cfg(feature = "native")]
pub use social::extract_reel;

// ─────────────────────────────────────────────────────────────────────────────
// §0. WEBFOLD — platform-agnostic entry point
// ─────────────────────────────────────────────────────────────────────────────

pub struct Webfold<B: FetchBackend> {
    backend: B,
}

impl<B: FetchBackend + Clone> Webfold<B> {
    pub fn new(backend: B) -> Self {
        Self { backend }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Fetch a URL and extract clean markdown.
    /// Equivalent to `webfold scrape <url>`.
    pub async fn scrape(&self, url: &str) -> Result<String, String> {
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 10,
            timeout_ms: 30000,
            ..Default::default()
        };
        let resp = self.backend.fetch(url, &opts).await?;
        let html = String::from_utf8_lossy(&resp.body).into_owned();
        let blocks = to_blocks(&html, url);
        let (md, _, _) = render(&blocks, None, 1);
        Ok(md)
    }

    /// Scrape a URL using the Three-Tier Dynamic Escalation Ladder (Clay's WA-3):
    /// 1. Tier 0 (Fast Path): Fetch via direct HTTP backend; extract with single-pass lexer.
    /// 2. If blocked (Cloudflare Turnstile, IUAM, reCAPTCHA, hCaptcha, WAF) or content is empty:
    ///    Escalate to Tier 2 stealth headless browser.
    pub async fn scrape_tiered(&self, url: &str) -> Result<String, String> {
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 10,
            timeout_ms: 30000,
            ..Default::default()
        };
        let resp = self.backend.fetch(url, &opts).await?;
        let html = String::from_utf8_lossy(&resp.body).into_owned();
        let blocks = to_blocks(&html, url);
        let (md, _, _) = render(&blocks, None, 1);
        let word_count = md.split_whitespace().count();

        // Classify response per WA-2
        let classification = classify_response(resp.status, &html, &resp.headers, word_count);

        match classification {
            BlockClassification::Clean => Ok(md),
            BlockClassification::Blocked { .. } => {
                // Tier 2 Escalation (Headless Browser with Stealth)
                #[cfg(feature = "native")]
                {
                    use crate::headless::Browser;
                    let mut browser = Browser::config().stealth(true).build();
                    let page_id = browser.new_page();
                    let page = browser
                        .page_mut(page_id)
                        .ok_or_else(|| "Failed to create headless page".to_string())?;
                    page.goto_async(url)
                        .await
                        .map_err(|_e| classification.format_diagnostic(url))?;
                    let page_md = page.markdown.clone();
                    if page_md.trim().is_empty() {
                        Err(classification.format_diagnostic(url))
                    } else {
                        Ok(page_md)
                    }
                }
                #[cfg(not(feature = "native"))]
                {
                    Err(classification.format_diagnostic(url))
                }
            }
            BlockClassification::Empty => {
                // If empty, escalate to headless browser to allow client JS rendering
                #[cfg(feature = "native")]
                {
                    use crate::headless::Browser;
                    let mut browser = Browser::config().stealth(true).build();
                    let page_id = browser.new_page();
                    let page = browser
                        .page_mut(page_id)
                        .ok_or_else(|| "Failed to create headless page".to_string())?;
                    page.goto_async(url)
                        .await
                        .map_err(|_e| classification.format_diagnostic(url))?;
                    let page_md = page.markdown.clone();
                    if page_md.trim().is_empty() {
                        Err(classification.format_diagnostic(url))
                    } else {
                        Ok(page_md)
                    }
                }
                #[cfg(not(feature = "native"))]
                {
                    Ok(md)
                }
            }
        }
    }

    /// Scrape a list of URLs in parallel, emitting JSONL results.
    ///
    /// `urls` is an iterator yielding one URL per item.
    /// `concurrency` limits how many pages are fetched simultaneously (default 16).
    ///
    /// Output JSONL: `{"url":"...","markdown":"...","error":"..."}` — markdown is empty
    /// and error is populated on failure.
    ///
    /// Returns `(pages_scraped, pages_per_second)` on success.
    pub async fn batch_scrape<C>(&self, urls: C, concurrency: usize) -> Result<(usize, f64), String>
    where
        C: IntoIterator<Item = String>,
        C::IntoIter: Send,
        B: 'static,
    {
        use std::sync::Arc;
        use tokio::sync::Semaphore;
        use tokio::task::JoinSet;

        let urls: Vec<String> = urls.into_iter().collect();
        let total = urls.len();
        let start = std::time::Instant::now();

        let sem = Arc::new(Semaphore::new(concurrency));
        let backend = self.backend.clone();

        let mut set = JoinSet::new();

        for url in urls {
            let sem = Arc::clone(&sem);
            let backend = backend.clone();
            set.spawn(async move {
                let _permit = sem.acquire().await.map_err(|e| e.to_string())?;
                let opts = FetchOptions {
                    follow_redirects: true,
                    max_redirects: 10,
                    timeout_ms: 30000,
                    ..Default::default()
                };
                let resp = backend.fetch(&url, &opts).await?;
                let html = String::from_utf8_lossy(&resp.body).into_owned();
                let blocks = to_blocks(&html, &url);
                let (md, _, _) = render(&blocks, None, 1);
                Ok::<_, String>((url, md))
            });
        }

        let mut ok_count = 0usize;
        let mut output = String::new();

        while let Some(result) = set.join_next().await {
            let (url, entry) = match result {
                Ok(Ok((url, md))) => (url, Ok(md)),
                Ok(Err(e)) => (String::new(), Err(e)),
                Err(e) => (String::new(), Err(format!("join error: {e}"))),
            };
            let line = match entry {
                Ok(md) => {
                    ok_count += 1;
                    format!(
                        "{{\"url\":{},\"markdown\":{},\"error\":\"\"}}",
                        json_escape(&url),
                        json_escape(&md)
                    )
                }
                Err(e) => format!(
                    "{{\"url\":{},\"markdown\":\"\",\"error\":{}}}",
                    json_escape(&url),
                    json_escape(&e)
                ),
            };
            output.push_str(&line);
            output.push('\n');
        }

        print!("{output}");

        let elapsed = start.elapsed().as_secs_f64();
        let pps = total as f64 / elapsed;
        Ok((ok_count, pps))
    }

    /// Fetch multiple URLs and extract content, aggregating a shared boilerplate template.
    /// Equivalent to `webfold crawl <url> --max <count>`.
    pub async fn crawl(&self, urls: &[String]) -> Result<Vec<(String, String)>, String> {
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 10,
            timeout_ms: 30000,
            ..Default::default()
        };
        let mut all: Vec<(String, Vec<Block>)> = Vec::new();
        let mut tmpl = Template::new();

        for url in urls {
            let resp = self.backend.fetch(url, &opts).await?;
            let html = String::from_utf8_lossy(&resp.body).into_owned();
            let blocks = to_blocks(&html, url);
            tmpl.fold(&blocks);
            all.push((url.clone(), blocks));
        }

        let mut results = Vec::new();
        for (url, blocks) in &all {
            let (md, _, _) = render(blocks, Some(&tmpl), 2);
            results.push((url.clone(), md));
        }
        Ok(results)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §1. SITEMAP_MAP — sitemap.xml recursive discovery + URL enumeration
// ─────────────────────────────────────────────────────────────────────────────

/// A single URL entry extracted from a sitemap.
#[derive(Debug, Clone, serde::Serialize)]
pub struct SitemapUrl {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lastmod: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changefreq: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<f32>,
}

/// Fetch and enumerate all URLs from a sitemap.xml (or sitemap_index.xml).
///
/// Recursively follows `<sitemap>` entries in index files.
/// Extracts `<loc>`, `<lastmod>`, `<changefreq>`, and `<priority>` for each URL.
///
/// Returns JSON: `{"url":"...","lastmod":"...","changefreq":"...","priority":0.5}`
pub async fn sitemap_map<B: FetchBackend + Clone>(
    backend: &B,
    sitemap_url: &str,
) -> Result<Vec<SitemapUrl>, String> {
    sitemap_recursive(backend, sitemap_url, false).await
}

async fn sitemap_recursive<B: FetchBackend + Clone>(
    backend: &B,
    url: &str,
    is_sitemap_index: bool,
) -> Result<Vec<SitemapUrl>, String> {
    let opts = FetchOptions {
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms: 30000,
        ..Default::default()
    };
    let resp = backend.fetch(url, &opts).await?;
    let body = String::from_utf8_lossy(&resp.body).into_owned();

    let is_index = is_sitemap_index
        || body.contains("<sitemapindex")
        || body.contains("<sitemap_index")
        || body.lines().any(|l| {
            let t = l.trim();
            t.starts_with("<sitemap>") || t.starts_with("<sitemap ")
        });

    let locs: Vec<String> = xml_matches(&body, "loc");

    let mut results = Vec::new();

    if is_index {
        for loc in locs {
            let sub = Box::pin(sitemap_recursive(backend, &loc, false)).await?;
            results.extend(sub);
        }
    } else {
        for loc in locs {
            let lastmod = xml_text_at(&body, &loc, "lastmod");
            let changefreq = xml_text_at(&body, &loc, "changefreq");
            let priority = xml_float_at(&body, &loc, "priority");
            results.push(SitemapUrl {
                url: loc,
                lastmod,
                changefreq,
                priority,
            });
        }
    }

    Ok(results)
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. XML HELPER — minimal sitemap/tag extraction without external deps
// ─────────────────────────────────────────────────────────────────────────────

/// Find all XML element values between matching open/close tags.
fn xml_matches(xml: &str, tag: &str) -> Vec<String> {
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let mut results = Vec::new();
    let mut i = 0;
    while i < xml.len() {
        if let Some(start) = xml[i..].find(&open_pat) {
            let abs = i + start;
            if let Some(end_tag) = xml[abs..].find('>') {
                let after_open = abs + end_tag + 1;
                if xml[abs + open_pat.len()..=abs + end_tag].contains('/') {
                    i = after_open;
                    continue;
                }
                if let Some(close_start) = xml[after_open..].find(&close_pat) {
                    let content = &xml[after_open..after_open + close_start];
                    results.push(content.to_string());
                    i = after_open + close_start + close_pat.len();
                    continue;
                }
            }
        }
        i += 1;
    }
    results
}

fn xml_text_at(xml: &str, parent_loc: &str, tag: &str) -> Option<String> {
    let open_url = "<url>";
    let close_url = "</url>";
    let loc_pos = xml.find(parent_loc)?;
    let url_start = loc_pos.checked_sub(open_url.len())?;
    let url_block_start = xml[..url_start].rfind(open_url)? + open_url.len();
    let url_block_rest = &xml[url_block_start..];
    let url_block_end = url_block_rest.find(close_url)? + close_url.len();
    let url_block = &xml[url_block_start..url_block_start + url_block_end];

    let open_pat = format!("<{tag}>");
    let close_pat = format!("</{tag}>");
    let tag_start = url_block.find(&open_pat)?;
    let content_start = tag_start + open_pat.len();
    let content_end = content_start + url_block[content_start..].find(&close_pat)?;
    let text = url_block[content_start..content_end].trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

fn xml_float_at(xml: &str, parent_loc: &str, tag: &str) -> Option<f32> {
    xml_text_at(xml, parent_loc, tag)?.parse().ok()
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. JSON ESCAPE — minimal utility for JSONL output
// ─────────────────────────────────────────────────────────────────────────────

fn json_escape(s: &str) -> String {
    let mut r = String::with_capacity(s.len() + 2);
    r.push('"');
    for c in s.chars() {
        match c {
            '"' => r.push_str("\\\""),
            '\\' => r.push_str("\\\\"),
            '\n' => r.push_str("\\n"),
            '\r' => r.push_str("\\r"),
            '\t' => r.push_str("\\t"),
            c if c.is_ascii_control() => {
                r.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => r.push(c),
        }
    }
    r.push('"');
    r
}

pub mod html_extract;

pub use html_extract::{
    chunk_markdown, insert_with, links, render, resolve, to_blocks, Block, ChunkSeed, Template,
    TextChunk,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_markdown_tiles_without_losing_bytes() {
        let md = "# Title\n\nFirst sentence. Second sentence. Third sentence.\n\nTail.";
        let chunks = chunk_markdown(md, 24);
        assert!(chunks.len() > 1);
        assert_eq!(chunks.chunk(0).unwrap().start, 0);
        assert_eq!(chunks.chunk(chunks.len() - 1).unwrap().end, md.len());
        let mut last = 0;
        for (_, chunk) in chunks.iter() {
            assert_eq!(chunk.start, last);
            last = chunk.end;
        }
    }

    #[test]
    fn chunk_markdown_keeps_utf8_boundaries() {
        let md = "Intro。第二段は長い。Tail paragraph with words.";
        let chunks = chunk_markdown(md, 10);
        for (_, c) in chunks.iter() {
            assert!(md.is_char_boundary(c.start));
            assert!(md.is_char_boundary(c.end));
            assert!(!c.as_str(md).is_empty());
        }
    }

    #[test]
    fn chunk_read_is_table_get() {
        let md = "First sentence. Second sentence. Third sentence.";
        let chunks = chunk_markdown(md, 16);
        assert_eq!(chunks.chunk(0).unwrap().as_str(md), "First sentence.");
    }

    #[test]
    fn json_escape_basic() {
        assert_eq!(&json_escape("hello"), "\"hello\"");
        assert_eq!(&json_escape("a\"b"), "\"a\\\"b\"");
        assert_eq!(&json_escape("a\nb"), "\"a\\nb\"");
        assert_eq!(&json_escape("a\\b"), "\"a\\\\b\"");
    }

    #[test]
    fn xml_matches_basic() {
        let xml = r#"<url><loc>https://example.com/</loc><lastmod>2024-01-01</lastmod></url>"#;
        let locs = xml_matches(xml, "loc");
        assert_eq!(locs, vec!["https://example.com/"]);
        let lastmods = xml_matches(xml, "lastmod");
        assert_eq!(lastmods, vec!["2024-01-01"]);
    }

    #[test]
    fn xml_matches_sitemap_index() {
        let xml = r#"<sitemapindex><sitemap><loc>https://example.com/sitemap1.xml</loc></sitemap></sitemapindex>"#;
        let locs = xml_matches(xml, "loc");
        assert_eq!(locs, vec!["https://example.com/sitemap1.xml"]);
    }

    #[test]
    fn sitemap_url_struct_serialization() {
        let u = SitemapUrl {
            url: "https://example.com/".to_string(),
            lastmod: Some("2024-01-01".to_string()),
            changefreq: Some("daily".to_string()),
            priority: Some(0.8),
        };
        let json = serde_json::to_string(&u).unwrap();
        assert!(json.contains("\"url\":\"https://example.com/\""));
        assert!(json.contains("\"lastmod\":\"2024-01-01\""));
        assert!(json.contains("\"changefreq\":\"daily\""));
        assert!(json.contains("\"priority\":0.8"));
    }
}
