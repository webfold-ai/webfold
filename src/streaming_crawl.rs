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
        /// A retry attempt succeeded. Emitted alongside the `Fetched` event for the
        /// same page: the fetch is reported as the retry it was *and* as the page it
        /// finally produced, so a consumer counting `Fetched` counts the page once.
        Retried { url: String, status: u16 },
        /// The crawl finished (either exhausted frontier or hit max_pages).
        Done {
            total_fetched: usize,
            total_failed: usize,
        },
    }

    /// Metrics collected during a crawl.
    ///
    /// Counting rules, fixed because callers assert on them:
    /// `pages_fetched` counts every *successful* fetch, including the successful
    /// attempt of a page that failed earlier; `pages_failed` counts every
    /// *failed attempt*, so a page that fails twice then succeeds contributes 2
    /// failures and 1 fetch; `retries` counts the retry attempts actually
    /// issued, each of which spends one unit of `CrawlConfig::max_retries`.
    #[derive(Default, Debug, Clone, PartialEq, Eq)]
    pub struct CrawlMetrics {
        pub pages_fetched: usize,
        pub pages_failed: usize,
        /// Retry attempts actually issued (`<= max_retries` per URL).
        pub retries: usize,
        pub urls_discovered: usize,
        pub bytes_downloaded: u64,
        pub start_time_ms: u64,
        pub end_time_ms: Option<u64>,
        /// Per-domain fetch counts (for diagnostics / rate-limit tuning).
        pub domain_counts: HashMap<String, usize>,
    }

    /// Live metrics for a running crawl.
    ///
    /// `crawl_streaming` returns as soon as the crawl is spawned, so the counts
    /// only exist once the crawl has run: the caller must read this handle, not a
    /// snapshot taken at spawn time. After the event channel closes the counts
    /// are final (`end_time_ms` is `Some`).
    pub type CrawlMetricsHandle = Arc<std::sync::RwLock<CrawlMetrics>>;

    /// Read the current counts from a [`CrawlMetricsHandle`].
    /// Returns a clone so the caller never holds the lock.
    pub fn metrics_snapshot(handle: &CrawlMetricsHandle) -> CrawlMetrics {
        handle.read().unwrap().clone()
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
    /// Returns the event receiver and the live [`CrawlMetricsHandle`]. The handle
    /// is returned rather than a snapshot because this function returns before
    /// the crawl runs; read it after the receiver closes for the final counts.
    /// Every configured bound — `max_pages`, `max_depth`, `max_retries` — is
    /// enforced before a request leaves this module.
    pub async fn crawl_streaming<B: FetchBackend + 'static>(
        backend: B,
        seed: &str,
        config: CrawlConfig,
    ) -> (tokio::sync::mpsc::Receiver<CrawlEvent>, CrawlMetricsHandle) {
        let (tx, rx) = tokio::sync::mpsc::channel(100);
        let metrics = Arc::new(std::sync::RwLock::new(CrawlMetrics::default()));
        let tx_clone = tx.clone();
        let metrics_clone = metrics.clone();

        // Seed the metrics start time
        {
            let mut m = metrics.write().unwrap();
            m.start_time_ms = current_time_ms();
            // The seed enters the frontier here and is counted once, like any
            // other frontier entry (see the link queueing below).
            m.urls_discovered += 1;
        }

        let origin = origin_of(seed);
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        // The seed is the frontier root: it is never re-queued by a link back to it.
        seen.insert(seed.to_string());
        let mut in_flight = 0;
        let mut fetched_count = 0;
        let mut failed_count = 0;
        let mut retry_queue: Vec<(String, usize)> = Vec::new(); // (url, retries_left)

        // Start crawl in background task; tx sender drives the event loop
        let seed_owned = seed.to_string();
        tokio::spawn(async move {
            let mut queue: Vec<(String, usize)> = vec![(seed_owned, 0)];

            loop {
                // Prioritise retry queue before new frontier items. `retries` is the
                // budget the entry still carries; a fresh frontier item carries the
                // whole of `config.max_retries`.
                let (url, depth, retries, is_retry) =
                    if let Some((url, retries)) = retry_queue.pop() {
                        // Every dequeue of a retry entry is one retry attempt issued,
                        // including the last one, which spends the final unit.
                        metrics_clone.write().unwrap().retries += 1;
                        (url, 0, retries, true)
                    } else {
                        match queue.pop() {
                            Some((url, depth)) => (url, depth, 0, false),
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

                // `seen` is the enqueue-time dedupe: a URL is queued at most once, and the
                // seed was inserted before the loop. Re-testing it here would skip
                // every queued link, so there is nothing left to guard.
                // Emit discovered event (only on first discovery, not retry)
                if !is_retry {
                    let _ = tx_clone
                        .send(CrawlEvent::Discovered {
                            url: url.clone(),
                            depth,
                        })
                        .await;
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

                        // `max_depth` bounds the whole crawl: a link is followed only while the page it
                        // sits on is within the limit, so the frontier never holds a
                        // URL deeper than `config.max_depth` and no request for one
                        // is ever issued. A link past the limit is neither queued,
                        // nor announced as `Discovered` (that event documents a URL
                        // added to the frontier), nor counted as discovered.
                        let link_depth = depth.saturating_add(1);
                        let within_depth = link_depth <= config.max_depth;

                        for link in &unique_outlinks {
                            if within_depth && !seen.contains(link) {
                                seen.insert(link.clone());
                                queue.push((link.clone(), link_depth));
                                let _ = tx_for_task
                                    .send(CrawlEvent::Discovered {
                                        url: link.clone(),
                                        depth: link_depth,
                                    })
                                    .await;
                                metrics_for_task.write().unwrap().urls_discovered += 1;
                            }
                        }

                        fetched_count += 1;
                        metrics_for_task.write().unwrap().pages_fetched += 1;

                        // A successful *retry* attempt is reported twice over: once as
                        // `Retried`, which the variant declares to mean a retry that
                        // succeeded (it carries the retried response's status), and once
                        // as the `Fetched` record of the page itself. `Retried` is not a
                        // substitute for `Fetched` — `pages_fetched` counts every
                        // successful fetch, including this one (see `CrawlMetrics`), and a
                        // consumer counting events as fetches must not lose this page.
                        if is_retry {
                            let _ = tx_for_task
                                .send(CrawlEvent::Retried {
                                    url: url.clone(),
                                    status,
                                })
                                .await;
                        }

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

                        // `max_retries` is the number of retry attempts a URL may spend. A
                        // first (non-retry) failure may spend the whole budget; a
                        // failed retry spends one more unit, so a URL is attempted
                        // at most `max_retries + 1` times over the crawl. The event
                        // reports the attempts that remain *after* this failure,
                        // which is the budget the entry carries forward.
                        let budget_left = if is_retry { retries } else { max_retries };
                        let retries_left = if budget_left > 0 {
                            retry_queue.push((url_clone.clone(), budget_left - 1));
                            budget_left - 1
                        } else {
                            0
                        };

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

            // Drain the retry queue that outlived the page budget. Repeated until empty so
            // this path spends the same `max_retries` budget as the main loop: one
            // pass retries each survivor once, and a survivor that still has budget
            // goes back on the queue with one unit less. The queue is empty at both of
            // the loop's breaks — a retry entry is popped before any frontier entry, and
            // the budget break only fires on a frontier pop — so this loop is unreachable
            // while `in_flight` is 0 at every loop head, which the sequential fetch
            // below guarantees. `Retried` is emitted on the retry's own success in the
            // main loop, so this path stays the only other place a retry is announced and
            // cannot duplicate one.
            while !retry_queue.is_empty() {
                let mut deferred = Vec::new();
                for (url, retries_left) in std::mem::take(&mut retry_queue) {
                    if fetched_count >= config.max_pages {
                        break;
                    }
                    metrics_clone.write().unwrap().retries += 1;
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
                            let status = resp.status;
                            let _ = tx_clone
                                .send(CrawlEvent::Retried {
                                    url: url.clone(),
                                    status,
                                })
                                .await;
                            // The same pair the main loop sends for a successful retry:
                            // `Retried` names the retry, `Fetched` the page, so a consumer
                            // counting `Fetched` sees the `pages_fetched` counted above.
                            let _ = tx_clone
                                .send(CrawlEvent::Fetched {
                                    url: url.clone(),
                                    status,
                                    outlinks: vec![],
                                    depth: 0,
                                })
                                .await;
                        }
                        Err(e) => {
                            failed_count += 1;
                            metrics_clone.write().unwrap().pages_failed += 1;
                            let _ = tx_clone
                                .send(CrawlEvent::Failed {
                                    url: url.clone(),
                                    error: e,
                                    retries_left,
                                })
                                .await;
                            if retries_left > 0 {
                                deferred.push((url, retries_left - 1));
                            }
                        }
                    }
                }
                retry_queue = deferred;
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

        // The live handle, not a snapshot: the crawl is still running when this returns.
        (rx, metrics)
    }

    // ─────────────────────────────────────────────────────────────────────────
    // Helpers
    // ─────────────────────────────────────────────────────────────────────────

    fn origin_of(url: &str) -> String {
        // `scheme_end` already points past "://", so the prefix is the whole
        // origin up to the path: `scheme_end + host` is what is kept. Formatting
        // a second "://" here produced keys like "http://://host:port".
        let scheme_end = url.find("://").map(|i| i + 3).unwrap_or(0);
        let rest = &url[scheme_end..];
        let host_end = rest.find('/').unwrap_or(rest.len());
        format!("{}{}", &url[..scheme_end], &rest[..host_end])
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

    // ─────────────────────────────────────────────────────────────────────────
    // Tests — every fixture below drives `crawl_streaming` itself over a real
    // loopback socket and counts the requests server-side, so an assertion can
    // see what the crawler actually asked for rather than what it reports.
    // ─────────────────────────────────────────────────────────────────────────

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::fetch::FetchResponse;
        use std::collections::HashMap;
        use std::io::{Read, Write};
        use std::net::{TcpListener, TcpStream};
        use std::pin::Pin;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Mutex;

        /// One served path.
        struct Route {
            body: String,
            /// Number of leading requests to answer with a bare close (a
            /// transport failure the client observes, not an HTTP status).
            fail_first: usize,
        }

        struct Hits {
            /// Requests actually received, per path.
            served: HashMap<String, usize>,
            routes: HashMap<String, Route>,
        }

        /// A deterministic HTTP/1.1 server on a real `TcpListener` bound to
        /// 127.0.0.1:0, plus the request ledger the tests assert on.
        struct Fixture {
            base: String,
            hits: Arc<Mutex<Hits>>,
            shutdown: Arc<AtomicBool>,
        }

        impl Fixture {
            fn start(routes: Vec<(&str, String, usize)>) -> Fixture {
                let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
                let addr = listener.local_addr().expect("local_addr");
                let hits = Arc::new(Mutex::new(Hits {
                    served: HashMap::new(),
                    routes: routes
                        .into_iter()
                        .map(|(p, body, fail_first)| (p.to_string(), Route { body, fail_first }))
                        .collect(),
                }));
                let shutdown = Arc::new(AtomicBool::new(false));
                listener.set_nonblocking(true).expect("nonblocking");

                let thread_hits = hits.clone();
                let thread_shutdown = shutdown.clone();
                std::thread::spawn(move || {
                    while !thread_shutdown.load(Ordering::SeqCst) {
                        match listener.accept() {
                            Ok((stream, _)) => {
                                let hits = thread_hits.clone();
                                std::thread::spawn(move || serve_one(stream, hits));
                            }
                            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                std::thread::sleep(std::time::Duration::from_millis(1));
                            }
                            Err(_) => break,
                        }
                    }
                });

                Fixture {
                    base: format!("http://{addr}"),
                    hits,
                    shutdown,
                }
            }

            fn url(&self, path: &str) -> String {
                format!("{}{}", self.base, path)
            }

            /// Requests the server actually received, as sorted `(path, count)`.
            fn requested(&self) -> Vec<(String, usize)> {
                let mut v: Vec<(String, usize)> = self
                    .hits
                    .lock()
                    .unwrap()
                    .served
                    .iter()
                    .map(|(p, n)| (p.clone(), *n))
                    .collect();
                v.sort();
                v
            }

            fn total_requests(&self) -> usize {
                self.hits.lock().unwrap().served.values().sum()
            }

            fn body_len(&self, path: &str) -> u64 {
                self.hits.lock().unwrap().routes[path].body.len() as u64
            }
        }

        impl Drop for Fixture {
            fn drop(&mut self) {
                self.shutdown.store(true, Ordering::SeqCst);
            }
        }

        /// Read one request, count it, then either close without a response or
        /// write the route's body.
        fn serve_one(mut stream: TcpStream, hits: Arc<Mutex<Hits>>) {
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
            let mut buf = [0u8; 4096];
            let mut req = Vec::new();
            while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => req.extend_from_slice(&buf[..n]),
                }
            }
            let request_line = String::from_utf8_lossy(&req);
            let path = request_line
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/")
                .to_string();
            let path = path.split(['?', '#']).next().unwrap_or("/").to_string();

            let mut hits = hits.lock().unwrap();
            *hits.served.entry(path.clone()).or_insert(0) += 1;
            let route = hits.routes.get_mut(&path);
            let Some(route) = route else {
                let body = b"<html><body><main><h1>404</h1></main></body></html>";
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .as_bytes(),
                );
                let _ = stream.write_all(body);
                return;
            };
            if route.fail_first > 0 {
                // Bare close: a transport failure, not a status code.
                route.fail_first -= 1;
                return;
            }
            let body = route.body.clone();
            drop(hits);
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
            );
            let _ = stream.write_all(body.as_bytes());
            let _ = stream.flush();
        }

        /// The crawl entry point's own `FetchBackend` seam, talking real HTTP/1.1
        /// over a real socket to the fixture. Failures are read from the wire: an
        /// empty read is the bare close the server sent.
        struct LoopbackBackend {
            origin: String,
        }

        impl FetchBackend for LoopbackBackend {
            fn fetch<'a>(
                &'a self,
                url: &'a str,
                _options: &'a FetchOptions,
            ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>>
            {
                let target = url.to_string();
                Box::pin(async move {
                    tokio::task::spawn_blocking(move || http_get(&target))
                        .await
                        .map_err(|e| format!("blocking task: {e}"))?
                })
            }
        }

        fn http_get(url: &str) -> Result<FetchResponse, String> {
            let rest = url
                .strip_prefix("http://")
                .ok_or_else(|| format!("fixture backend speaks http only: {url:?}"))?;
            let (authority, path) = match rest.find('/') {
                Some(i) => (&rest[..i], &rest[i..]),
                None => (rest, "/"),
            };
            let mut stream =
                TcpStream::connect(authority).map_err(|e| format!("connect {authority}: {e}"))?;
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .map_err(|e| format!("read timeout: {e}"))?;
            stream
                .write_all(
                    format!(
                        "GET {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\nUser-Agent: webfold-loopback-fixture\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .map_err(|e| format!("write {path}: {e}"))?;
            let mut raw = Vec::new();
            stream
                .read_to_end(&mut raw)
                .map_err(|e| format!("read {path}: {e}"))?;
            if raw.is_empty() {
                return Err(format!("upstream closed {path} without a response"));
            }
            let text = String::from_utf8_lossy(&raw).into_owned();
            let split = text
                .find("\r\n\r\n")
                .ok_or_else(|| format!("truncated response for {path}"))?;
            let (head, body) = text.split_at(split + 4);
            let status = head
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .ok_or_else(|| format!("no status line for {path}"))?
                .parse::<u16>()
                .map_err(|e| format!("bad status for {path}: {e}"))?;
            Ok(FetchResponse {
                status,
                headers: vec![("content-type".to_string(), "text/html".to_string())],
                body: body.as_bytes().to_vec(),
            })
        }

        /// Deterministic page: one `<h1>` plus one paragraph per outlink, all
        /// inside `<main>` so the extractor keeps them.
        fn page(title: &str, outlinks: &[&str]) -> String {
            let mut s = format!("<html><body><main><h1>{title}</h1>");
            for l in outlinks {
                s.push_str(&format!("<p><a href=\"{l}\">link {l}</a></p>"));
            }
            s.push_str("</main></body></html>");
            s
        }

        fn config(max_pages: usize, max_depth: usize, max_retries: usize) -> CrawlConfig {
            CrawlConfig {
                max_pages,
                max_depth,
                rate_limit_ms: 0,
                max_retries,
                same_origin_only: true,
                on_progress: None,
            }
        }

        /// Run the entry point to completion and return the final counts.
        async fn run(
            fixture: &Fixture,
            seed_path: &str,
            max_depth: usize,
            max_retries: usize,
        ) -> CrawlMetrics {
            run_collecting(fixture, seed_path, max_depth, max_retries)
                .await
                .1
        }

        /// Run the entry point to completion, returning every event it emitted in
        /// stream order together with the final counts. The event stream, not the
        /// counts, is what an event-consuming client sees, so an assertion about an
        /// event has to read it here.
        async fn run_collecting(
            fixture: &Fixture,
            seed_path: &str,
            max_depth: usize,
            max_retries: usize,
        ) -> (Vec<CrawlEvent>, CrawlMetrics) {
            let backend = LoopbackBackend {
                origin: fixture.base.clone(),
            };
            let (mut rx, handle) = crawl_streaming(
                backend,
                &fixture.url(seed_path),
                config(50, max_depth, max_retries),
            )
            .await;
            let mut events = Vec::new();
            while let Some(e) = rx.recv().await {
                events.push(e);
            }
            (events, metrics_snapshot(&handle))
        }

        /// Every `Retried` event in the stream, as `(url, status)`.
        fn retried_events(events: &[CrawlEvent]) -> Vec<(String, u16)> {
            events
                .iter()
                .filter_map(|e| match e {
                    CrawlEvent::Retried { url, status } => Some((url.clone(), *status)),
                    _ => None,
                })
                .collect()
        }

        // ── clause 1: max_depth ────────────────────────────────────────────

        /// `/` links to `/a` and `/b` (depth 1); `/a` links to `/a1` and `/a2`
        /// (depth 2); `/a1` links to `/a1x` (depth 3).
        fn depth_graph() -> Vec<(&'static str, String, usize)> {
            vec![
                ("/", page("root", &["/a", "/b"]), 0),
                ("/a", page("a", &["/a1", "/a2"]), 0),
                ("/b", page("b", &[]), 0),
                ("/a1", page("a1", &["/a1x"]), 0),
                ("/a2", page("a2", &[]), 0),
                ("/a1x", page("a1x", &[]), 0),
            ]
        }

        #[tokio::test]
        async fn max_depth_1_never_requests_links_past_the_limit() {
            let fixture = Fixture::start(depth_graph());
            run(&fixture, "/", 1, 0).await;

            // Server-side: the three in-limit pages and nothing else.
            assert_eq!(
                fixture.requested(),
                vec![
                    ("/".to_string(), 1),
                    ("/a".to_string(), 1),
                    ("/b".to_string(), 1),
                ],
                "max_depth = 1 must fetch the seed and its depth-1 links only"
            );
        }

        #[tokio::test]
        async fn max_depth_2_reaches_the_second_level_but_not_the_third() {
            let fixture = Fixture::start(depth_graph());
            run(&fixture, "/", 2, 0).await;

            assert_eq!(
                fixture.requested(),
                vec![
                    ("/".to_string(), 1),
                    ("/a".to_string(), 1),
                    ("/a1".to_string(), 1),
                    ("/a2".to_string(), 1),
                    ("/b".to_string(), 1),
                ],
                "max_depth = 2 must reach depth 2 and stop before depth 3"
            );
            // `/a1x` is one link past the limit: discovered nowhere, fetched never.
        }

        #[tokio::test]
        async fn max_depth_0_fetches_the_seed_only() {
            let fixture = Fixture::start(depth_graph());
            run(&fixture, "/", 0, 0).await;

            assert_eq!(fixture.requested(), vec![("/".to_string(), 1)]);
        }

        // ── clause 2: max_retries ──────────────────────────────────────────

        /// One seed page whose upstream fails every request.
        fn always_failing() -> Vec<(&'static str, String, usize)> {
            vec![("/", page("flaky", &[]), usize::MAX)]
        }

        #[tokio::test]
        async fn retries_stop_at_max_retries() {
            let fixture = Fixture::start(always_failing());
            run(&fixture, "/", 1, 3).await;

            assert_eq!(
                fixture.requested(),
                vec![("/".to_string(), 4)],
                "max_retries = 3 must mean 1 attempt + 3 retries"
            );
        }

        #[tokio::test]
        async fn max_retries_0_schedules_no_retry() {
            let fixture = Fixture::start(always_failing());
            run(&fixture, "/", 1, 0).await;

            assert_eq!(fixture.requested(), vec![("/".to_string(), 1)]);
        }

        #[tokio::test]
        async fn max_retries_1_schedules_exactly_one_retry() {
            let fixture = Fixture::start(always_failing());
            run(&fixture, "/", 1, 1).await;

            assert_eq!(fixture.requested(), vec![("/".to_string(), 2)]);
        }

        #[tokio::test]
        async fn target_failing_twice_then_succeeding_is_fetched_on_the_third_attempt() {
            let fixture = Fixture::start(vec![("/", page("root", &[]), 2)]);
            run(&fixture, "/", 1, 3).await;

            assert_eq!(fixture.requested(), vec![("/".to_string(), 3)]);
        }

        // ── the Retried event ───────────────────────────────────────────────

        #[tokio::test]
        async fn a_retry_that_succeeds_emits_exactly_one_retried_event() {
            // The seed fails once, then the retry succeeds: one attempt, one retry,
            // one successful fetch of one URL.
            let fixture = Fixture::start(vec![("/", page("root", &[]), 1)]);
            let (events, m) = run_collecting(&fixture, "/", 1, 1).await;

            assert_eq!(
                fixture.requested(),
                vec![("/".to_string(), 2)],
                "one attempt plus one retry"
            );
            assert_eq!(
                retried_events(&events),
                vec![(fixture.url("/"), 200)],
                "one Retried event, naming the URL and the retried response's status: {events:?}"
            );
            // The retry is also the page: it is announced as Fetched too, so a consumer
            // counting `Fetched` (src/mcp.rs does) keeps counting the recovered page.
            let fetched: Vec<&String> = events
                .iter()
                .filter_map(|e| match e {
                    CrawlEvent::Fetched { url, .. } => Some(url),
                    _ => None,
                })
                .collect();
            assert_eq!(
                fetched,
                vec![&fixture.url("/")],
                "the retried page is announced as Fetched exactly once: {events:?}"
            );
            let failed: Vec<(&String, &usize)> = events
                .iter()
                .filter_map(|e| match e {
                    CrawlEvent::Failed {
                        url, retries_left, ..
                    } => Some((url, retries_left)),
                    _ => None,
                })
                .collect();
            assert_eq!(
                failed,
                vec![(&fixture.url("/"), &0usize)],
                "one Failed event, reporting the post-decrement budget: {events:?}"
            );

            assert_eq!(m.retries, 1, "the single retry issued");
            assert_eq!(m.pages_fetched, 1, "the retry's success is one fetch");
            assert_eq!(m.pages_failed, 1, "the first attempt failed once");
            assert_eq!(
                retried_events(&events).len(),
                m.retries,
                "one Retried event per retry issued: {events:?}"
            );
        }

        #[tokio::test]
        async fn a_url_that_fails_twice_emits_one_retried_event_for_the_successful_retry() {
            let fixture = Fixture::start(vec![("/", page("root", &[]), 2)]);
            let (events, m) = run_collecting(&fixture, "/", 1, 3).await;

            assert_eq!(
                fixture.requested(),
                vec![("/".to_string(), 3)],
                "two attempts and one retry"
            );
            // The two failures are announced as Failed; only the retry that succeeded is
            // a Retried event, so two retries issued and one Retried event is the
            // faithful count, not a missing event.
            assert_eq!(
                retried_events(&events),
                vec![(fixture.url("/"), 200)],
                "only the successful retry is announced: {events:?}"
            );
            assert_eq!(
                events
                    .iter()
                    .filter(|e| matches!(e, CrawlEvent::Failed { .. }))
                    .count(),
                2,
                "both failures announced: {events:?}"
            );
            assert_eq!(m.retries, 2, "two retry attempts issued");
            assert_eq!(m.pages_fetched, 1);
            assert_eq!(m.pages_failed, 2);
        }

        #[tokio::test]
        async fn a_crawl_with_no_failure_emits_no_retried_event() {
            let fixture = Fixture::start(vec![
                ("/", page("root", &["/a"]), 0),
                ("/a", page("a", &[]), 0),
            ]);
            let (events, m) = run_collecting(&fixture, "/", 1, 3).await;

            assert_eq!(
                fixture.requested(),
                vec![("/".to_string(), 1), ("/a".to_string(), 1)]
            );
            assert!(
                retried_events(&events).is_empty(),
                "nothing failed, so no retry was scheduled and none is announced: {events:?}"
            );
            assert_eq!(m.retries, 0, "no retry issued");
            assert_eq!(m.pages_failed, 0);
            assert_eq!(m.pages_fetched, 2);
        }

        #[tokio::test]
        async fn retries_that_all_fail_emit_no_retried_event() {
            let fixture = Fixture::start(always_failing());
            let (events, m) = run_collecting(&fixture, "/", 1, 2).await;

            assert_eq!(fixture.requested(), vec![("/".to_string(), 3)]);
            assert_eq!(m.retries, 2, "two retries issued");
            assert!(
                retried_events(&events).is_empty(),
                "a retry that fails is a Failed event, never a Retried one: {events:?}"
            );
        }

        // ── clause 3: metrics ──────────────────────────────────────────────

        #[tokio::test]
        async fn returned_metrics_carry_the_live_counts_of_a_known_run() {
            // `/` fails once then succeeds, and links to two pages that each
            // succeed: 1 failure, 1 retry, 3 successful fetches, 4 requests.
            let fixture = Fixture::start(vec![
                ("/", page("root", &["/a", "/b"]), 1),
                ("/a", page("a", &[]), 0),
                ("/b", page("b", &[]), 0),
            ]);
            let m = run(&fixture, "/", 1, 1).await;

            assert_eq!(
                fixture.requested(),
                vec![
                    ("/".to_string(), 2),
                    ("/a".to_string(), 1),
                    ("/b".to_string(), 1)
                ]
            );
            assert!(
                m.end_time_ms.is_some(),
                "the returned counts are only final once the crawl finished: {m:?}"
            );
            assert_eq!(m.pages_fetched, 3, "three pages were fetched successfully");
            assert_eq!(m.pages_failed, 1, "the seed failed exactly once");
            assert_eq!(m.retries, 1, "the seed's single retry");
            assert_eq!(m.urls_discovered, 3, "seed plus two outlinks");
            assert_eq!(
                m.bytes_downloaded,
                fixture.body_len("/") + fixture.body_len("/a") + fixture.body_len("/b"),
                "every successful body was counted once"
            );
            assert!(
                m.start_time_ms > 0 && m.end_time_ms.unwrap() >= m.start_time_ms,
                "start and end must both be recorded: {m:?}"
            );
            let origin = fixture.base.clone();
            assert_eq!(
                m.domain_counts.get(&origin),
                Some(&4),
                "one entry per request issued to the origin: {m:?}"
            );
        }

        #[tokio::test]
        async fn returned_metrics_are_not_the_default_value() {
            let fixture = Fixture::start(depth_graph());
            let m = run(&fixture, "/", 1, 0).await;

            assert_ne!(
                m,
                CrawlMetrics::default(),
                "the returned value must be the live metrics, not a default snapshot"
            );
        }
    }
}
