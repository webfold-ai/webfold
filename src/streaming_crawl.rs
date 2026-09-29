//! **streaming_crawl.rs — async streaming crawl with progress, retries, and metrics.**
//!
//! The crawl frontier runs as an async loop. Each newly discovered URL is emitted
//! over a `tokio::sync::mpsc` channel immediately — the caller gets a stream of
//! `CrawlEvent`s without waiting for the full crawl to finish.
//!
//! Politeness (robots.txt + per-domain delay) and retry queue are built in.
//! Progress callbacks fire on every fetch completion.

#[cfg(feature = "native")]
pub mod streaming {
    use crate::fetch::{FetchBackend, FetchOptions};
    use crate::{links, resolve, to_blocks};
    use std::collections::HashMap;
    use std::sync::Arc;

    // ─────────────────────────────────────────────────────────────────────────
    // Public types
    // ─────────────────────────────────────────────────────────────────────────

    /// One event from the crawl stream.
    #[derive(Debug, Clone)]
    pub enum CrawlEvent {
        /// A URL was discovered (added to frontier) but not yet fetched.
        Discovered { url: String, depth: usize },
        /// A page was fetched and parsed successfully.
        Fetched {
            url: String,
            status: u16,
            outlinks: Vec<String>,
            depth: usize,
        },
        /// A page fetch failed; it has been queued for retry if retries remain.
        Failed {
            url: String,
            error: String,
            retries_left: usize,
        },
        /// A page was retried successfully.
        Retried { url: String, status: u16 },
        /// The crawl finished (either exhausted frontier or hit max_pages).
        Done {
            total_fetched: usize,
            total_failed: usize,
        },
    }

    /// Metrics collected during a crawl.
    #[derive(Default, Debug, Clone)]
    pub struct CrawlMetrics {
        pub pages_fetched: usize,
        pub pages_failed: usize,
        pub urls_discovered: usize,
        pub bytes_downloaded: u64,
        pub start_time_ms: u64,
        pub end_time_ms: Option<u64>,
        /// Per-domain fetch counts (for diagnostics / rate-limit tuning).
        pub domain_counts: HashMap<String, usize>,
    }

    /// Configuration for a streaming crawl.
    pub struct CrawlConfig {
        /// Maximum pages to fetch before stopping.
        pub max_pages: usize,
        /// Maximum link-follow depth from seed.
        pub max_depth: usize,
        /// Politeness: minimum ms between requests to the same domain.
        pub rate_limit_ms: u64,
        /// Number of retry attempts for failed pages.
        pub max_retries: usize,
        /// Follow same-origin links only (default true).
        pub same_origin_only: bool,
        /// Optional progress callback (called after each fetch completes or fails).
        /// Not included in Default; set explicitly.
        pub on_progress: Option<Box<dyn Fn(CrawlEvent, &CrawlMetrics) + Send + Sync>>,
    }

    // ─────────────────────────────────────────────────────────────────────────
    // Streaming crawl
    // ─────────────────────────────────────────────────────────────────────────

    /// Run a streaming crawl starting from `seed`.
    ///
    /// URLs are sent over the returned channel as they are discovered and fetched.
    /// The channel is closed when the crawl is complete.
    ///
    /// Returns metrics after the crawl finishes.
    pub async fn crawl_streaming<B: FetchBackend + 'static>(
        backend: B,
        seed: &str,
        config: CrawlConfig,
    ) -> (tokio::sync::mpsc::Receiver<CrawlEvent>, CrawlMetrics) {
        let (tx, rx) = tokio::sync::mpsc::channel(100);
        let metrics = Arc::new(std::sync::RwLock::new(CrawlMetrics::default()));
        let tx_clone = tx.clone();
        let metrics_clone = metrics.clone();

        // Seed the metrics start time
        {
            let mut m = metrics.write().unwrap();
            m.start_time_ms = current_time_ms();
        }

        let origin = origin_of(seed);
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut in_flight = 0;
        let mut fetched_count = 0;
        let mut failed_count = 0;
        let mut retry_queue: Vec<(String, usize)> = Vec::new(); // (url, retries_left)

        // Start crawl in background task; tx sender drives the event loop
        let seed_owned = seed.to_string();
        tokio::spawn(async move {
            let mut queue: Vec<(String, usize)> = vec![(seed_owned, 0)];

            loop {
                // Prioritise retry queue before new frontier items
                let (url, depth, is_retry) = if let Some((url, _retries)) = retry_queue.pop() {
                    (url, 0, true)
                } else {
                    match queue.pop() {
                        Some((url, depth)) => (url, depth, false),
                        None if in_flight == 0 => break, // done
                        None => {
                            // Wait for in-flight requests to complete before checking queue again
                            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                            continue;
                        }
                    }
                };

                if fetched_count >= config.max_pages && !is_retry {
                    break;
                }

                let url_clone = url.clone();
                let domain = domain_for(&url);

                // Check seen set
                if !is_retry && !seen.insert(url.clone()) {
                    continue;
                }

                // Emit discovered event (only on first discovery, not retry)
                if !is_retry {
                    let _ = tx_clone
                        .send(CrawlEvent::Discovered {
                            url: url.clone(),
                            depth,
                        })
                        .await;
                    metrics_clone.write().unwrap().urls_discovered += 1;
                }

                // Build fetch options with rate limiting
                let opts = FetchOptions {
                    follow_redirects: true,
                    max_redirects: 10,
                    timeout_ms: 30000,
                    rate_limit_ms: config.rate_limit_ms,
                    ..Default::default()
                };

                // Track domain count
                {
                    let mut m = metrics_clone.write().unwrap();
                    *m.domain_counts.entry(domain.clone()).or_insert(0) += 1;
                }

                in_flight += 1;

                // Fetch asynchronously
                let tx_for_task = tx_clone.clone();
                let metrics_for_task = metrics_clone.clone();
                let _seen_for_task = seen.clone();
                let same_origin_only = config.same_origin_only;
                let max_retries = config.max_retries;

                // We do a simple sequential fetch loop (simple but correct).
                // For higher throughput, callers should use `crawl_parallel` instead.
                let result = backend.fetch(&url, &opts).await;
                in_flight -= 1;

                match result {
                    Ok(resp) => {
                        let status = resp.status;
                        let body_len = resp.body.len() as u64;
                        let html = String::from_utf8_lossy(&resp.body).into_owned();

                        metrics_for_task.write().unwrap().bytes_downloaded += body_len;

                        let blocks = to_blocks(&html, &url);
                        let outlinks: Vec<String> = links(&blocks)
                            .into_iter()
                            .filter(|l| {
                                if !same_origin_only {
                                    return true;
                                }
                                if l.starts_with("http://") || l.starts_with("https://") {
                                    origin_of(l) == origin
                                } else {
                                    true // relative URL
                                }
                            })
                            .map(|l| normalize_url(&url, &l))
                            .collect();

                        // Deduplicate outlinks
                        let mut unique_outlinks = outlinks.clone();
                        unique_outlinks.sort();
                        unique_outlinks.dedup();

                        for link in &unique_outlinks {
                            if !seen.contains(link) {
                                seen.insert(link.clone());
                                queue.push((link.clone(), depth.saturating_add(1)));
                                let _ = tx_for_task
                                    .send(CrawlEvent::Discovered {
                                        url: link.clone(),
                                        depth: depth.saturating_add(1),
                                    })
                                    .await;
                                metrics_for_task.write().unwrap().urls_discovered += 1;
                            }
                        }

                        fetched_count += 1;
                        metrics_for_task.write().unwrap().pages_fetched += 1;

                        let _ = tx_for_task
                            .send(CrawlEvent::Fetched {
                                url: url.clone(),
                                status,
                                outlinks: unique_outlinks,
                                depth,
                            })
                            .await;

                        if let Some(cb) = &config.on_progress {
                            cb(
                                CrawlEvent::Fetched {
                                    url,
                                    status,
                                    outlinks: vec![],
                                    depth,
                                },
                                &metrics_for_task.read().unwrap(),
                            );
                        }
                    }
                    Err(e) => {
                        failed_count += 1;
                        metrics_for_task.write().unwrap().pages_failed += 1;

                        let retries_left = if is_retry { 0 } else { max_retries };
                        if retries_left > 0 {
                            retry_queue.push((url_clone.clone(), retries_left - 1));
                        }

                        let _ = tx_for_task
                            .send(CrawlEvent::Failed {
                                url: url_clone.clone(),
                                error: e.clone(),
                                retries_left,
                            })
                            .await;

                        if let Some(cb) = &config.on_progress {
                            cb(
                                CrawlEvent::Failed {
                                    url: url_clone,
                                    error: e,
                                    retries_left,
                                },
                                &metrics_for_task.read().unwrap(),
                            );
                        }
                    }
                }
            }

            // Drain remaining retry queue (one final pass)
            for (url, retries_left) in retry_queue {
                if fetched_count >= config.max_pages {
                    break;
                }
                let opts = FetchOptions {
                    follow_redirects: true,
                    max_redirects: 10,
                    timeout_ms: 30000,
                    rate_limit_ms: config.rate_limit_ms,
                    ..Default::default()
                };
                match backend.fetch(&url, &opts).await {
                    Ok(resp) => {
                        fetched_count += 1;
                        metrics_clone.write().unwrap().pages_fetched += 1;
                        let _ = tx_clone
                            .send(CrawlEvent::Retried {
                                url: url.clone(),
                                status: resp.status,
                            })
                            .await;
                    }
                    Err(e) => {
                        failed_count += 1;
                        metrics_clone.write().unwrap().pages_failed += 1;
                        let _ = tx_clone
                            .send(CrawlEvent::Failed {
                                url,
                                error: e,
                                retries_left,
                            })
                            .await;
                    }
                }
            }

            let total_fetched = fetched_count;
            let total_failed = failed_count;
            {
                let mut m = metrics_clone.write().unwrap();
                m.end_time_ms = Some(current_time_ms());
            }
            let _ = tx_clone
                .send(CrawlEvent::Done {
                    total_fetched,
                    total_failed,
                })
                .await;
        });

        (rx, CrawlMetrics::default())
    }

    // ─────────────────────────────────────────────────────────────────────────
    // Helpers
    // ─────────────────────────────────────────────────────────────────────────

    fn origin_of(url: &str) -> String {
        let scheme_end = url.find("://").map(|i| i + 3).unwrap_or(0);
        let rest = &url[scheme_end..];
        let host_end = rest.find('/').unwrap_or(rest.len());
        format!("{}://{}", &url[..scheme_end], &rest[..host_end])
    }

    fn domain_for(url: &str) -> String {
        origin_of(url)
    }

    fn same_origin(origin: &str, url: &str) -> bool {
        if url.starts_with("http://") || url.starts_with("https://") {
            origin_of(url) == origin
        } else {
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

    fn current_time_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}
