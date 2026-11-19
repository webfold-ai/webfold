//! **bulk.rs — a sitemap or a URL list in, one Markdown file per page out.**
//!
//! ```text
//! sitemap URL(s) | urls file  →  filter by prefix → dedupe → seeded shuffle → limit
//!   → bounded-concurrency fetch (robots.txt, per-host delay, one retry)
//!   → main-content extraction → out/NNNNN.md
//!   → out/manifest.csv  out/failures.csv  out/summary.json  out/urls.txt
//! ```
//!
//! The shape is the "scrape a whole docs site into a folder of Markdown" job. A page that
//! comes back with HTTP 200 but no extractable content is a failure and is listed, not
//! counted as saved: "completed" is not "saved".
//!
//! Resume: `urls.txt` records the selected URL list, so a second run with `resume` skips every
//! index whose `NNNNN.md` already exists and non-empty, and fetches only the rest.

use crate::fetch::{FetchBackend, FetchOptions};
use crate::news_crawl::{detect_seed_kind, parse_rss, parse_sitemap, SeedKind};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Largest sitemap body kept after decompression.
const MAX_SITEMAP_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct BulkOptions {
    pub out: PathBuf,
    /// Keep only URLs that start with one of these prefixes (empty keeps all).
    pub include: Vec<String>,
    /// Keep at most this many URLs (0 keeps all).
    pub limit: usize,
    /// Seed for the deterministic shuffle applied before `limit`; `None` keeps sitemap order.
    pub shuffle_seed: Option<u64>,
    pub concurrency: usize,
    /// Minimum ms between requests to one host.
    pub rate_limit_ms: u64,
    pub timeout_ms: u64,
    pub resume: bool,
    /// Child sitemaps followed from a sitemap index.
    pub max_sitemaps: usize,
}

impl Default for BulkOptions {
    fn default() -> Self {
        Self {
            out: PathBuf::from("bulk-out"),
            include: Vec::new(),
            limit: 0,
            shuffle_seed: Some(42),
            concurrency: 32,
            rate_limit_ms: 0,
            timeout_ms: 30_000,
            resume: false,
            max_sitemaps: 64,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct BulkSummary {
    pub selected: usize,
    pub saved: usize,
    pub resumed: usize,
    pub failed: usize,
    pub html_bytes: u64,
    pub markdown_bytes: u64,
    pub concurrency: usize,
    pub elapsed_ms: u64,
}

impl BulkSummary {
    /// Pages saved in this run per second of wall time (resumed pages are not counted).
    pub fn pages_per_second(&self) -> f64 {
        self.saved as f64 / (self.elapsed_ms.max(1) as f64 / 1000.0)
    }
}

/// Deterministic xorshift64* so a given seed always selects the same pages.
fn shuffle<T>(items: &mut [T], seed: u64) {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for i in (1..items.len()).rev() {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let r = state.wrapping_mul(0x2545_F491_4F6C_DD1D);
        items.swap(i, (r % (i as u64 + 1)) as usize);
    }
}

fn gunzip_if_needed(body: Vec<u8>) -> Result<String, String> {
    if body.starts_with(&[0x1f, 0x8b]) {
        let mut text = Vec::new();
        flate2::read::GzDecoder::new(body.as_slice())
            .take(MAX_SITEMAP_BYTES + 1)
            .read_to_end(&mut text)
            .map_err(|e| format!("gzip: {e}"))?;
        if text.len() as u64 > MAX_SITEMAP_BYTES {
            return Err("sitemap larger than 256 MiB after decompression".into());
        }
        return Ok(String::from_utf8_lossy(&text).into_owned());
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

async fn fetch_text(
    backend: &Arc<dyn FetchBackend>,
    url: &str,
    timeout_ms: u64,
) -> Result<String, String> {
    let options = FetchOptions {
        user_agent: Some(format!("webfold-bulk/{}", env!("CARGO_PKG_VERSION"))),
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms,
        ..Default::default()
    };
    let response = backend.fetch(url, &options).await?;
    if response.status != 200 {
        return Err(format!("{url}: http {}", response.status));
    }
    gunzip_if_needed(response.body)
}

fn urls_from_body(body: &str, source: &str) -> (SeedKind, Vec<String>) {
    let kind = detect_seed_kind(body);
    let links = match kind {
        SeedKind::Rss => parse_rss(body, source),
        SeedKind::Atom => crate::news_crawl::parse_atom(body, source),
        SeedKind::Sitemap | SeedKind::SitemapIndex => parse_sitemap(body, source),
        SeedKind::Unknown => Vec::new(),
    };
    (kind, links.into_iter().map(|l| l.url).collect())
}

/// Expands sitemap, sitemap-index, feed and plain URL-list sources into one URL list, then
/// filters, de-duplicates, shuffles (when seeded) and truncates it.
pub async fn resolve_urls(
    backend: &Arc<dyn FetchBackend>,
    sources: &[String],
    options: &BulkOptions,
) -> Result<Vec<String>, String> {
    let mut urls: Vec<String> = Vec::new();
    for source in sources {
        let body = if source.starts_with("http://") || source.starts_with("https://") {
            fetch_text(backend, source, options.timeout_ms).await?
        } else {
            gunzip_if_needed(std::fs::read(source).map_err(|e| format!("{source}: {e}"))?)?
        };
        let (kind, found) = urls_from_body(&body, source);
        match kind {
            SeedKind::SitemapIndex => {
                for child in found.into_iter().take(options.max_sitemaps) {
                    let child_body = fetch_text(backend, &child, options.timeout_ms).await?;
                    urls.extend(urls_from_body(&child_body, &child).1);
                }
            }
            SeedKind::Unknown => {
                // Not a feed or sitemap: a list of URLs, one per line.
                urls.extend(
                    body.lines()
                        .map(str::trim)
                        .filter(|l| l.starts_with("http://") || l.starts_with("https://"))
                        .map(str::to_owned),
                );
            }
            _ => urls.extend(found),
        }
    }
    let mut seen = std::collections::HashSet::new();
    urls.retain(|u| {
        (options.include.is_empty() || options.include.iter().any(|p| u.starts_with(p.as_str())))
            && seen.insert(u.clone())
    });
    if let Some(seed) = options.shuffle_seed {
        shuffle(&mut urls, seed);
    }
    if options.limit > 0 {
        urls.truncate(options.limit);
    }
    Ok(urls)
}

fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

struct Row {
    index: usize,
    url: String,
    outcome: Result<Saved, String>,
}

struct Saved {
    status: u16,
    html_bytes: usize,
    markdown_bytes: usize,
    fetch_ms: u64,
    title: String,
    resumed: bool,
}

fn extract_markdown(html: &str, base: &str) -> (String, String) {
    let (all, contexts) = crate::html_extract::to_blocks_with_ctx(html, base);
    let blocks = crate::html_extract::main_select::select_main(
        all,
        &contexts,
        crate::html_extract::main_select::DEFAULT_THRESHOLD,
    );
    let title = blocks
        .iter()
        .find_map(|b| b.md.strip_prefix("# ").map(|t| t.trim().to_owned()))
        .unwrap_or_default();
    let (markdown, _, _) = crate::render(&blocks, None, 1);
    (markdown, title)
}

fn looks_like_html(content_type: Option<&str>, body: &[u8]) -> bool {
    match content_type {
        Some(ct) => {
            let ct = ct.to_ascii_lowercase();
            ct.contains("html")
                || ct.contains("xml")
                || (ct.starts_with("text/") && !ct.contains("css"))
        }
        None => body.iter().take(2048).any(|b| *b == b'<'),
    }
}

async fn one_page(
    backend: Arc<dyn FetchBackend>,
    options: FetchOptions,
    index: usize,
    url: String,
    out: PathBuf,
    done: Arc<AtomicUsize>,
    total: usize,
) -> Row {
    let file = out.join(format!("{index:05}.md"));
    let started = Instant::now();
    let mut attempt = 0;
    let outcome = loop {
        attempt += 1;
        match backend.fetch(&url, &options).await {
            Ok(response) if response.status == 200 => {
                let content_type = response
                    .headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                    .map(|(_, v)| v.as_str());
                if !looks_like_html(content_type, &response.body) {
                    break Err(format!("not html: {}", content_type.unwrap_or("unknown")));
                }
                let html = crate::charset::decode(content_type, &response.body).text;
                let (markdown, title) = extract_markdown(&html, &url);
                if markdown.trim().is_empty() {
                    break Err("http 200 but no content extracted".to_owned());
                }
                break match std::fs::write(&file, markdown.as_bytes()) {
                    Ok(()) => Ok(Saved {
                        status: 200,
                        html_bytes: html.len(),
                        markdown_bytes: markdown.len(),
                        fetch_ms: started.elapsed().as_millis() as u64,
                        title,
                        resumed: false,
                    }),
                    Err(e) => Err(format!("write {}: {e}", file.display())),
                };
            }
            Ok(response) if (response.status == 429 || response.status >= 500) && attempt < 2 => {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Ok(response) => break Err(format!("http {}", response.status)),
            Err(error) if attempt < 2 => {
                let _ = error;
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(error) => break Err(error),
        }
    };
    let n = done.fetch_add(1, Ordering::Relaxed) + 1;
    if n % 500 == 0 || n == total {
        eprintln!("[bulk] {n}/{total} pages processed");
    }
    Row {
        index,
        url,
        outcome,
    }
}

/// Fetches and extracts every URL, writing `NNNNN.md`, `manifest.csv`, `failures.csv`,
/// `summary.json` and `urls.txt` under `options.out`.
pub async fn run(
    backend: Arc<dyn FetchBackend>,
    urls: Vec<String>,
    options: &BulkOptions,
) -> std::io::Result<BulkSummary> {
    std::fs::create_dir_all(&options.out)?;
    std::fs::write(options.out.join("urls.txt"), urls.join("\n") + "\n")?;
    let started = Instant::now();
    let total = urls.len();
    let fetch_options = FetchOptions {
        user_agent: Some(format!("webfold-bulk/{}", env!("CARGO_PKG_VERSION"))),
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms: options.timeout_ms,
        // robots.txt and the per-host gate engage only when this is above zero, so bulk
        // always asks for at least 1 ms: robots.txt is honoured on every run.
        rate_limit_ms: options.rate_limit_ms.max(1),
        ..Default::default()
    };
    let semaphore = Arc::new(tokio::sync::Semaphore::new(options.concurrency.max(1)));
    let done = Arc::new(AtomicUsize::new(0));
    let mut rows: Vec<Row> = Vec::with_capacity(total);
    let mut handles = Vec::new();
    for (index, url) in urls.into_iter().enumerate() {
        let file = options.out.join(format!("{index:05}.md"));
        if options.resume {
            if let Ok(meta) = std::fs::metadata(&file) {
                if meta.len() > 0 {
                    rows.push(Row {
                        index,
                        url,
                        outcome: Ok(Saved {
                            status: 0,
                            html_bytes: 0,
                            markdown_bytes: meta.len() as usize,
                            fetch_ms: 0,
                            title: String::new(),
                            resumed: true,
                        }),
                    });
                    continue;
                }
            }
        }
        let permit = semaphore.clone().acquire_owned().await.expect("semaphore");
        let (backend, opts, out, done) = (
            backend.clone(),
            fetch_options.clone(),
            options.out.clone(),
            done.clone(),
        );
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            one_page(backend, opts, index, url, out, done, total).await
        }));
    }
    let pending = handles.len();
    for handle in handles {
        match handle.await {
            Ok(row) => rows.push(row),
            Err(e) => rows.push(Row {
                index: usize::MAX,
                url: String::new(),
                outcome: Err(format!("task: {e}")),
            }),
        }
    }
    let _ = pending;
    rows.sort_by_key(|r| r.index);

    let mut summary = BulkSummary {
        selected: total,
        concurrency: options.concurrency.max(1),
        ..BulkSummary::default()
    };
    let mut manifest =
        String::from("index,url,file,status,html_bytes,markdown_bytes,fetch_ms,title\n");
    let mut failures = String::from("index,url,error\n");
    for row in &rows {
        match &row.outcome {
            Ok(saved) => {
                if saved.resumed {
                    summary.resumed += 1;
                } else {
                    summary.saved += 1;
                }
                summary.html_bytes += saved.html_bytes as u64;
                summary.markdown_bytes += saved.markdown_bytes as u64;
                manifest.push_str(&format!(
                    "{},{},{:05}.md,{},{},{},{},{}\n",
                    row.index,
                    csv_field(&row.url),
                    row.index,
                    saved.status,
                    saved.html_bytes,
                    saved.markdown_bytes,
                    saved.fetch_ms,
                    csv_field(&saved.title)
                ));
            }
            Err(error) => {
                summary.failed += 1;
                failures.push_str(&format!(
                    "{},{},{}\n",
                    row.index,
                    csv_field(&row.url),
                    csv_field(error)
                ));
            }
        }
    }
    summary.elapsed_ms = started.elapsed().as_millis() as u64;
    std::fs::write(options.out.join("manifest.csv"), manifest)?;
    std::fs::write(options.out.join("failures.csv"), failures)?;
    let mut file = std::fs::File::create(options.out.join("summary.json"))?;
    file.write_all(
        serde_json::to_string_pretty(&summary)
            .unwrap_or_default()
            .as_bytes(),
    )?;
    Ok(summary)
}

/// `webfold bulk <sitemap-url|urls-file>... --out DIR [options]`; returns the exit code.
pub fn cmd(args: &[String]) -> i32 {
    let usage = "usage: webfold bulk <sitemap-url|feed-url|urls-file>... --out DIR [--include PREFIX]... [--limit N] [--seed N | --no-shuffle]\n         [--concurrency N] [--delay-ms N] [--timeout-ms N] [--resume] [--http-cache DIR]\n  Writes DIR/NNNNN.md (one Markdown file per page), manifest.csv, failures.csv, summary.json, urls.txt.\n  --resume reuses DIR/urls.txt and skips pages already saved.\n  --allow-loopback (or WEBFOLD_ALLOW_LOOPBACK=1) lets this run reach a service on 127.0.0.1/::1.";
    let mut options = BulkOptions::default();
    let mut sources: Vec<String> = Vec::new();
    let mut http_cache: Option<String> = None;
    let mut no_shuffle = false;
    let mut iter = args.iter().skip(2);
    while let Some(arg) = iter.next() {
        let mut value = |name: &str| -> Result<String, String> {
            iter.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        let result: Result<(), String> = match arg.as_str() {
            "--out" => value("--out").map(|v| options.out = PathBuf::from(v)),
            "--include" => value("--include").map(|v| options.include.push(v)),
            "--limit" => value("--limit").and_then(|v| {
                v.parse()
                    .map(|n| options.limit = n)
                    .map_err(|_| "--limit needs a number".into())
            }),
            "--seed" => value("--seed").and_then(|v| {
                v.parse()
                    .map(|n| options.shuffle_seed = Some(n))
                    .map_err(|_| "--seed needs a number".into())
            }),
            "--concurrency" => value("--concurrency").and_then(|v| {
                v.parse()
                    .map(|n| options.concurrency = n)
                    .map_err(|_| "--concurrency needs a number".into())
            }),
            "--delay-ms" => value("--delay-ms").and_then(|v| {
                v.parse()
                    .map(|n| options.rate_limit_ms = n)
                    .map_err(|_| "--delay-ms needs a number".into())
            }),
            "--timeout-ms" => value("--timeout-ms").and_then(|v| {
                v.parse()
                    .map(|n| options.timeout_ms = n)
                    .map_err(|_| "--timeout-ms needs a number".into())
            }),
            "--http-cache" => value("--http-cache").map(|v| http_cache = Some(v)),
            "--no-shuffle" => {
                no_shuffle = true;
                Ok(())
            }
            "--resume" => {
                options.resume = true;
                Ok(())
            }
            // The process-wide destination policy is set by `main` (the same flag as everywhere else);
            // here the flag only has to be accepted.
            "--allow-loopback" => Ok(()),
            other if other.starts_with("--") => Err(format!("unknown option {other}")),
            other => {
                sources.push(other.to_owned());
                Ok(())
            }
        };
        if let Err(message) = result {
            eprintln!("{message}\n{usage}");
            return 2;
        }
    }
    if no_shuffle {
        options.shuffle_seed = None;
    }
    if sources.is_empty() && !options.resume {
        eprintln!("{usage}");
        return 2;
    }
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("tokio runtime: {e}");
            return 1;
        }
    };
    let backend: Arc<dyn FetchBackend> = crate::http_cache::with_http_cache(
        Arc::new(crate::fetch::native::NativeFetcher::new().with_keep_alive(true)),
        http_cache,
    );
    let outcome: Result<BulkSummary, String> = runtime.block_on(async {
        let saved_list = options.out.join("urls.txt");
        let urls = if options.resume && saved_list.exists() {
            std::fs::read_to_string(&saved_list)
                .map_err(|e| e.to_string())?
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(str::to_owned)
                .collect()
        } else {
            resolve_urls(&backend, &sources, &options).await?
        };
        if urls.is_empty() {
            return Err("no URLs selected (check the sources and --include)".to_owned());
        }
        eprintln!(
            "[bulk] {} URL(s) selected, concurrency {}",
            urls.len(),
            options.concurrency.max(1)
        );
        run(backend.clone(), urls, &options)
            .await
            .map_err(|e| e.to_string())
    });
    match outcome {
        Ok(s) => {
            eprintln!(
                "[bulk] {} saved, {} resumed, {} failed of {} selected in {:.1}s ({:.1} pages/s) → {}",
                s.saved,
                s.resumed,
                s.failed,
                s.selected,
                s.elapsed_ms as f64 / 1000.0,
                s.pages_per_second(),
                Path::new(&options.out).display()
            );
            i32::from(s.failed > 0 && s.saved + s.resumed == 0)
        }
        Err(e) => {
            eprintln!("bulk failed: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shuffle_is_deterministic_and_a_permutation() {
        let mut a: Vec<u32> = (0..100).collect();
        let mut b = a.clone();
        shuffle(&mut a, 42);
        shuffle(&mut b, 42);
        assert_eq!(a, b);
        let mut sorted = a.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..100).collect::<Vec<_>>());
        let mut c: Vec<u32> = (0..100).collect();
        shuffle(&mut c, 7);
        assert_ne!(a, c);
    }

    #[test]
    fn csv_fields_are_quoted_when_needed() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    }

    #[test]
    fn gzip_and_plain_bodies_both_read() {
        use std::io::Write as _;
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(b"<urlset></urlset>").unwrap();
        let gz = encoder.finish().unwrap();
        assert_eq!(gunzip_if_needed(gz).unwrap(), "<urlset></urlset>");
        assert_eq!(gunzip_if_needed(b"plain".to_vec()).unwrap(), "plain");
    }
}
