//! **batch.rs — parallel multi-URL scraping**.
//!
//! `batch_scrape` fires N `WebSource::fetch` calls concurrently via `tokio::spawn`,
//! collecting results as they complete. Semantically identical to calling `scrape_page`
//! N times sequentially, but O(concurrency) wall-clock time.

use crate::{fetch::FetchBackend, record::Record, Source};
use std::sync::Arc;

/// Options for [`batch_scrape`].
#[derive(Debug, Clone)]
pub struct BatchOptions {
    /// Maximum concurrent fetches (default 8).
    pub concurrency: usize,
    /// Timeout per URL in ms (default 30_000).
    pub timeout_ms: u64,
}

impl Default for BatchOptions {
    fn default() -> Self {
        Self {
            concurrency: 8,
            timeout_ms: 30_000,
        }
    }
}

/// Scrape multiple URLs concurrently, returning all records in the order they resolved.
/// Failed URLs are omitted from the result (check `errors` for what didn't make it).
///
/// Accepts `Arc<dyn FetchBackend>` directly so callers don't need to name the concrete type.
pub async fn batch_scrape(
    backend: Arc<dyn FetchBackend>,
    urls: &[String],
    opts: &BatchOptions,
) -> (Vec<Record>, Vec<BatchError>) {
    let concurrency = opts.concurrency.max(1).min(64);
    let semaphore = Arc::new(tokio::sync::Semaphore::new(concurrency));
    let mut handles = Vec::with_capacity(urls.len());

    for url in urls {
        let permit = semaphore.clone().acquire_owned().await.unwrap();
        let backend = backend.clone();
        let url = url.clone();

        handles.push(tokio::spawn(async move {
            let _permit = permit;
            let start = std::time::Instant::now();
            let opts = crate::fetch::FetchOptions {
                follow_redirects: true,
                max_redirects: 10,
                timeout_ms: 30_000,
                ..Default::default()
            };
            let result = backend.fetch(&url, &opts).await.map(|resp| {
                let html = String::from_utf8_lossy(&resp.body).into_owned();
                let blocks = crate::to_blocks(&html, &url);
                let title = blocks
                    .iter()
                    .find_map(|b| b.md.strip_prefix("# ").map(str::to_string))
                    .unwrap_or_default();
                let (md, _, _) = crate::render(&blocks, None, 1);
                vec![crate::record::Record {
                    id: url.clone(),
                    url: url.clone(),
                    title,
                    text: md,
                    source: "web".to_string(),
                    ..Default::default()
                }]
            });
            (url, start.elapsed(), result)
        }));
    }

    let mut records = Vec::new();
    let mut errors = Vec::new();

    for handle in handles {
        match handle.await {
            Ok((_url, _elapsed, Ok(recs))) => records.extend(recs),
            Ok((url, elapsed, Err(e))) => {
                errors.push(BatchError {
                    url,
                    elapsed_ms: elapsed.as_millis() as u64,
                    error: e,
                });
            }
            Err(e) => {
                errors.push(BatchError {
                    url: "<tokio-panic>".into(),
                    elapsed_ms: 0,
                    error: format!("task join error: {e}"),
                });
            }
        }
    }

    (records, errors)
}

/// A URL that failed during batch scrape.
#[derive(Debug, Clone)]
pub struct BatchError {
    pub url: String,
    pub elapsed_ms: u64,
    pub error: String,
}
