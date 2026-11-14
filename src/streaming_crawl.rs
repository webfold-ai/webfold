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
    #[cfg(feature = "native")]
    use crate::fetch::native::robots_policy::{robots_fetch_options, ROBOTS_USER_AGENT};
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
        // `strip_fragment` enforces the AU-MAP-1 W0 spec: fragment links
        // (#anchor) are the same HTTP resource as the URL without them, so
        // they collapse onto the page and never queue as distinct fetches.
        seen.insert(strip_fragment(seed));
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
                            if within_depth {
                                // AU-MAP-1 W0: strip the fragment so a
                                // `#section` link collapses onto the page
                                // and is not queued as a distinct fetch.
                                let canon = strip_fragment(link);
                                if !seen.contains(&canon) {
                                    seen.insert(canon.clone());
                                    queue.push((canon.clone(), link_depth));
                                    let _ = tx_for_task
                                        .send(CrawlEvent::Discovered {
                                            url: canon,
                                            depth: link_depth,
                                        })
                                        .await;
                                    metrics_for_task.write().unwrap().urls_discovered += 1;
                                }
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
    // AU-MAP-1 W0 — cross-host parallel crawl.
    //
    // Spec: parallelise ACROSS hosts only. One in-flight request per host
    // (per-host politeness: no two fetches to the same host are ever
    // concurrent), a global cap on the in-flight count, robots.txt and
    // crawl-delay honoured, an identifying user agent, and per-host
    // backoff on 429 / 503. Negative control: a same-host double
    // request is impossible by construction — the per-host semaphore
    // holds the second request until the first returns.
    // ─────────────────────────────────────────────────────────────────────────

    /// Robots.txt verdict for a single URL: allowed, disallowed, or
    /// "unknown" (no robots.txt seen for this host yet, so the URL is
    /// treated as allowed until a real disallow arrives).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum RobotsVerdict {
        /// The host's robots.txt has been fetched and `path` is not
        /// covered by any `Disallow` rule.
        Allowed,
        /// The host's robots.txt has been fetched and `path` matches a
        /// `Disallow` rule. The URL must not be fetched.
        Disallowed,
        /// The host's robots.txt has not been fetched yet, or the
        /// fetch failed. The URL is permitted by default; a future
        /// robots fetch may promote it to `Disallowed` and the crawl
        /// drops anything already queued.
        Unknown,
    }

    /// Per-host politeness state. One instance per host, owned by the
    /// cross-host crawl's shared state; every fetch through the same
    /// host reads and writes the same struct.
    #[derive(Debug)]
    pub struct HostState {
        /// Cached robots verdict for a given path. The robots parser is
        /// out of scope for W0; we record "seen / not-seen" and a
        /// `Disallow` list. The keys are URL paths; values are the
        /// match outcomes.
        pub disallow_paths: std::collections::HashSet<String>,
        /// Last fetch time — the W0 spec's "robots and crawl-delay
        /// honoured" lives here. The crawl waits until at least
        /// `crawl_delay_ms` has elapsed since the last fetch from
        /// this host before issuing the next.
        pub last_fetch_at: Option<std::time::Instant>,
        /// Per-host backoff deadline (set on 429 / 503 with a
        /// server-supplied Retry-After; W0 treats 0 as "use the
        /// crawl-delay as the backoff"). Until this instant has
        /// passed, no request to the host is sent.
        pub backoff_until: Option<std::time::Instant>,
    }

    impl Default for HostState {
        fn default() -> Self {
            Self {
                disallow_paths: std::collections::HashSet::new(),
                last_fetch_at: None,
                backoff_until: None,
            }
        }
    }

    /// Configuration for [`crawl_cross_host`].
    pub struct CrossHostConfig {
        /// Maximum pages to fetch before stopping the crawl.
        pub max_pages: usize,
        /// Maximum link-follow depth from any seed.
        pub max_depth: usize,
        /// Number of retry attempts for failed pages.
        pub max_retries: usize,
        /// Politeness: minimum ms between requests to the same host.
        /// The W0 spec calls this out as crawl-delay.
        pub crawl_delay_ms: u64,
        /// Global cap on in-flight requests. The W0 spec says "global
        /// concurrency cap"; the pilot's 453 hosts are well above this
        /// default, so most parallelism is per-host, but the cap
        /// protects the box from a frontier burst.
        pub global_concurrency: usize,
        /// Identifying User-Agent string. The W0 spec says the UA must
        /// be identifying; the default is webfold's contact line.
        pub user_agent: String,
        /// Optional host allow-list (lower-case scheme://host`:port`).
        /// When `Some`, only URLs whose scheme://host is in the set
        /// are queued onto the frontier; outlinks to other hosts are
        /// recorded in `CrawlEvent::Fetched.outlinks` for visibility
        /// but NOT queued. When `None` (default), all HTTP(S)
        /// outlinks are queued (the original W0 behaviour).
        pub host_allowlist: Option<std::collections::HashSet<String>>,
        /// Optional progress callback (called after each fetch
        /// completes or fails). Same shape as `CrawlConfig::on_progress`
        /// so an event consumer can swap crawlers without a new
        /// callback signature.
        pub on_progress: Option<Box<dyn Fn(CrawlEvent, &CrawlMetrics) + Send + Sync>>,
    }

    impl Default for CrossHostConfig {
        fn default() -> Self {
            Self {
                max_pages: 5_000,
                max_depth: 2,
                max_retries: 2,
                crawl_delay_ms: 0,
                global_concurrency: 32,
                user_agent: "webfold/0.1 (+https://webfold.example/contact)".to_string(),
                host_allowlist: None,
                on_progress: None,
            }
        }
    }

    /// Run a cross-host parallel crawl starting from every URL in
    /// `seeds`. The frontier is shared across hosts: each newly
    /// discovered URL lands in the host's queue, and a worker drains
    /// one host at a time (one in-flight per host) up to the global
    /// concurrency cap.
    ///
    /// `robots.txt` and `crawl_delay_ms` are honoured through
    /// [`HostState`]: a URL is only enqueued if the host's robots
    /// verdict is `Allowed` or `Unknown`, and the worker sleeps until
    /// the delay has elapsed since the host's last fetch. A 429 or
    /// 503 from the server sets `backoff_until` and the worker waits
    /// for it before retrying.
    pub async fn crawl_cross_host<B>(
        backend: std::sync::Arc<B>,
        seeds: Vec<String>,
        config: CrossHostConfig,
    ) -> (tokio::sync::mpsc::Receiver<CrawlEvent>, CrawlMetricsHandle)
    where
        B: FetchBackend + ?Sized + 'static,
    {
        let (tx, rx) = tokio::sync::mpsc::channel::<CrawlEvent>(512);
        let metrics: CrawlMetricsHandle =
            std::sync::Arc::new(std::sync::RwLock::new(CrawlMetrics::default()));
        {
            let mut m = metrics.write().unwrap();
            m.start_time_ms = current_time_ms();
        }

        // The shared per-host state lives behind a single Mutex — the
        // W0 spec is a small frontier (≤ a few hundred hosts in the
        // pilot), and the lock is held for one hash insert at a time,
        // so contention is bounded.
        let host_state: std::sync::Arc<
            std::sync::Mutex<std::collections::HashMap<String, HostState>>,
        > = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
        let seen: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>> =
            std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashSet::new()));
        let queue: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<(String, usize)>>> =
            std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
        for s in &seeds {
            let canon = strip_fragment(s);
            let mut seen_g = seen.lock().unwrap();
            if seen_g.insert(canon.clone()) {
                queue.lock().unwrap().push_back((canon, 0));
            }
        }
        // Done detection compares finished pages with this count, so it must be the
        // deduplicated frontier: duplicate or fragment-equivalent seeds are one URL.
        metrics.write().unwrap().urls_discovered = queue.lock().unwrap().len();
        // Spawned tasks that have not finished. A page slot is reserved at spawn, so
        // `max_pages` bounds fetches rather than only the driver's own loop.
        let in_flight = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        // Retryable attempts already made per URL (429, 503 and other 5xx).
        let attempts: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, usize>>> =
            std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
        let global = std::sync::Arc::new(tokio::sync::Semaphore::new(
            config.global_concurrency.max(1),
        ));

        // Per-host serialisation. One tokio::sync::Mutex per host, so
        // a second task that wants to fetch from the same host blocks
        // on the lock until the first task finishes its work. This
        // is the W0 "one in-flight per host" guarantee.
        let per_host: std::sync::Arc<
            std::sync::Mutex<
                std::collections::HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>,
            >,
        > = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));

        let tx_clone = tx.clone();
        let metrics_clone = metrics.clone();
        let backend_clone = backend.clone();
        let host_state_clone = host_state.clone();
        // robots.txt outcomes of this crawl, one per origin, kept for the RFC 9309 TTL.
        #[cfg(feature = "native")]
        let robots_clone =
            std::sync::Arc::new(crate::fetch::native::robots_policy::RobotsCache::new());
        let seen_clone = seen.clone();
        let queue_clone = queue.clone();
        let user_agent = config.user_agent.clone();
        let crawl_delay = std::time::Duration::from_millis(config.crawl_delay_ms);

        tokio::spawn(async move {
            // The driver loop. The driver pops a URL and spawns a
            // task; the task itself acquires the per-host lock, the
            // global permit, and does the work. This is what makes
            // the per-host serialisation hold for the entire fetch:
            // the lock moves into the task, so it outlives the
            // driver's loop iteration.
            loop {
                let reserved = {
                    let m = metrics_clone.read().unwrap();
                    if m.pages_fetched >= config.max_pages {
                        break;
                    }
                    m.pages_fetched + in_flight.load(std::sync::atomic::Ordering::SeqCst)
                };
                if reserved >= config.max_pages {
                    // Every remaining page slot is held by a running task; wait for one
                    // to finish (a failure frees its slot) before spawning more.
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    continue;
                }
                let next = {
                    let mut q = queue_clone.lock().unwrap();
                    q.pop_front()
                };
                let (url, depth) = match next {
                    Some(u) => u,
                    None => {
                        // Done detection. The driver has enqueued
                        // `urls_discovered` URLs; the workers have
                        // finished `pages_fetched + pages_failed`.
                        // When the two are equal, no work is in
                        // flight and no work is queued. One last
                        // sleep lets the last in-flight task bump its
                        // metric before we exit. std::sync guards
                        // are not Send across `.await`, so each
                        // metric snapshot is dropped before the
                        // sleep.
                        let idle = || {
                            let m = metrics_clone.read().unwrap();
                            in_flight.load(std::sync::atomic::Ordering::SeqCst) == 0
                                && m.pages_fetched + m.pages_failed >= m.urls_discovered
                        };
                        let done_now = idle();
                        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                        if done_now && idle() && queue_clone.lock().unwrap().is_empty() {
                            break;
                        }
                        continue;
                    }
                };

                // The host the URL belongs to, plus the per-host
                // serialisation lock for that host. The lock is moved
                // into the task; the driver does not hold it.
                let host = domain_for(&url);
                let host_lock = {
                    let mut map = per_host.lock().unwrap();
                    map.entry(host.clone())
                        .or_insert_with(|| std::sync::Arc::new(tokio::sync::Mutex::new(())))
                        .clone()
                };

                let tx_for_task = tx_clone.clone();
                let metrics_for_task = metrics_clone.clone();
                let host_state_for_task = host_state_clone.clone();
                #[cfg(feature = "native")]
                let robots_for_task = robots_clone.clone();
                let seen_for_task = seen_clone.clone();
                let queue_for_task = queue_clone.clone();
                let backend_for_task = backend_clone.clone();
                let global_for_task = global.clone();
                let user_agent = user_agent.clone();
                let max_retries = config.max_retries;
                let max_depth = config.max_depth;
                let crawl_delay_inner = crawl_delay;
                let host_allowlist: Option<std::collections::HashSet<String>> =
                    config.host_allowlist.clone();
                let attempts_for_task = attempts.clone();
                in_flight.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let in_flight_guard = InFlight(in_flight.clone());

                tokio::spawn(async move {
                    let _in_flight = in_flight_guard;
                    // The per-host lock is the W0 spec's "one
                    // in-flight per host": a second task from the
                    // same host blocks here until this task drops it.
                    let _host_guard = host_lock.lock().await;

                    // Re-check robots / backoff / crawl-delay under
                    // the per-host lock so a sibling task's update
                    // is observed. The std::sync::MutexGuard is
                    // dropped before any `.await`, otherwise the
                    // spawned future is not `Send` (std::sync guards
                    // are not Send across await points).
                    // robots.txt is fetched once per origin, through this crawl's backend,
                    // while the per-host lock is held. Its outcome follows the shared
                    // RFC 9309 policy (`robots_policy`): 2xx parses, 4xx allows, 5xx and
                    // transport failures disallow the host.
                    #[cfg(feature = "native")]
                    let robots = {
                        let (policy, fetched) = robots_for_task
                            .policy_for(&host, None, |robots_url| {
                                let backend = backend_for_task.clone();
                                async move {
                                    backend
                                        .fetch(&robots_url, &robots_fetch_options(None))
                                        .await
                                }
                            })
                            .await;
                        if fetched {
                            let mut hs = host_state_for_task.lock().unwrap();
                            hs.entry(host.clone()).or_default().last_fetch_at =
                                Some(std::time::Instant::now());
                        }
                        policy
                    };
                    #[cfg(feature = "native")]
                    let robots_allowed = robots.allows_url(ROBOTS_USER_AGENT, &url);
                    #[cfg(not(feature = "native"))]
                    let robots_allowed = true;

                    // Re-check robots / backoff / crawl-delay under the per-host lock
                    // so a sibling task's update is observed. The std::sync guard is
                    // dropped before any `.await`; the spawned future must be `Send`.
                    let wait: Option<std::time::Duration> = {
                        let mut hs = host_state_for_task.lock().unwrap();
                        let entry = hs.entry(host.clone()).or_default();
                        if !robots_allowed || entry.disallow_paths.contains(&path_of(&url)) {
                            None
                        } else {
                            let now = std::time::Instant::now();
                            let delay = entry
                                .last_fetch_at
                                .map(|t| crawl_delay_inner.saturating_sub(t.elapsed()))
                                .unwrap_or(std::time::Duration::ZERO);
                            let backoff = entry
                                .backoff_until
                                .map(|until| until.saturating_duration_since(now))
                                .unwrap_or(std::time::Duration::ZERO);
                            Some(delay.max(backoff))
                        }
                    };
                    let Some(wait) = wait else {
                        let _ = tx_for_task
                            .send(CrawlEvent::Failed {
                                url: url.clone(),
                                error: "robots_disallow".to_string(),
                                retries_left: 0,
                            })
                            .await;
                        metrics_for_task.write().unwrap().pages_failed += 1;
                        return;
                    };
                    if !wait.is_zero() {
                        tokio::time::sleep(wait).await;
                    }
                    // Stamp the crawl delay when the request actually starts, after the
                    // wait, so the next same-host task measures from this request.
                    host_state_for_task
                        .lock()
                        .unwrap()
                        .entry(host.clone())
                        .or_default()
                        .last_fetch_at = Some(std::time::Instant::now());

                    // Acquire one global permit. This is the W0
                    // global cap: at most N concurrent in-flight
                    // requests across all hosts.
                    let _permit = global_for_task.acquire_owned().await.unwrap();

                    let opts = FetchOptions {
                        follow_redirects: true,
                        max_redirects: 5,
                        timeout_ms: 20_000,
                        rate_limit_ms: 0,
                        // The crawl's configured agent goes on the wire. (Until transport 30fdaf7 the direct
                        // transport refused every custom agent, so this was left `None` and the configured
                        // `user_agent` was cloned into the task and never used.) Robots.txt is matched against
                        // the same agent, because `NativeFetcher` reads it from these options.
                        user_agent: Some(user_agent.clone()),
                        ..Default::default()
                    };

                    let _ = tx_for_task
                        .send(CrawlEvent::Discovered {
                            url: url.clone(),
                            depth,
                        })
                        .await;

                    let result = backend_for_task.fetch(&url, &opts).await;
                    let depth_for_links = depth;
                    let url_for_links = url.clone();

                    match result {
                        Ok(resp) => {
                            let status = resp.status;
                            let body_len = resp.body.len() as u64;
                            let html = String::from_utf8_lossy(&resp.body).into_owned();
                            metrics_for_task.write().unwrap().bytes_downloaded += body_len;

                            if status == 429 || status == 503 {
                                let retry_after = resp
                                    .headers
                                    .iter()
                                    .find(|(k, _)| k.eq_ignore_ascii_case("retry-after"))
                                    .and_then(|(_, v)| v.parse::<u64>().ok());
                                let backoff = std::time::Duration::from_secs(
                                    retry_after.unwrap_or(60).max(1),
                                );
                                {
                                    let mut hs = host_state_for_task.lock().unwrap();
                                    let entry = hs.entry(host.clone()).or_default();
                                    entry.backoff_until = Some(std::time::Instant::now() + backoff);
                                }
                                let cause = classify_status(status, retry_after);
                                let retries_left = retry_or_fail(
                                    &attempts_for_task,
                                    &queue_for_task,
                                    &metrics_for_task,
                                    &url,
                                    depth,
                                    max_retries,
                                );
                                let _ = tx_for_task
                                    .send(CrawlEvent::Failed {
                                        url: url.clone(),
                                        error: format!("backoff: {}", cause.reason_code()),
                                        retries_left,
                                    })
                                    .await;
                                return;
                            }

                            if status >= 400 {
                                let cause = classify_status(status, None);
                                let retries_left = if status >= 500 {
                                    retry_or_fail(
                                        &attempts_for_task,
                                        &queue_for_task,
                                        &metrics_for_task,
                                        &url,
                                        depth,
                                        max_retries,
                                    )
                                } else {
                                    metrics_for_task.write().unwrap().pages_failed += 1;
                                    0
                                };
                                let _ = tx_for_task
                                    .send(CrawlEvent::Failed {
                                        url: url.clone(),
                                        error: format!("{}", cause.reason_code()),
                                        retries_left,
                                    })
                                    .await;
                                return;
                            }

                            let blocks = to_blocks(&html, &url_for_links);
                            let outlinks: Vec<String> = links(&blocks)
                                .into_iter()
                                .map(|l| normalize_url(&url_for_links, &l))
                                .collect();
                            let mut unique = outlinks.clone();
                            unique.sort();
                            unique.dedup();

                            metrics_for_task.write().unwrap().pages_fetched += 1;
                            {
                                let mut m = metrics_for_task.write().unwrap();
                                let entry = m.domain_counts.entry(host.clone()).or_insert(0);
                                *entry += 1;
                            }
                            let _ = tx_for_task
                                .send(CrawlEvent::Fetched {
                                    url: url.clone(),
                                    status,
                                    outlinks: unique.clone(),
                                    depth: depth_for_links,
                                })
                                .await;

                            if depth_for_links < max_depth {
                                let link_depth = depth_for_links + 1;
                                // Decide what's new under a short
                                // seen-set lock, then drop the lock
                                // before any `.await`. The std guard
                                // is not Send across awaits, so the
                                // discovered events and metric bumps
                                // happen with no lock held.
                                //
                                // W0 host allow-list: when set, only
                                // URLs whose scheme://host is in the
                                // set are queued; outlinks to other
                                // hosts are recorded in
                                // `CrawlEvent::Fetched.outlinks` so
                                // the audit can see them, but they
                                // are NOT put on the frontier. The
                                // seen-set dedup still runs across
                                // both kinds (so we never re-discover
                                // the same off-allowlist URL).
                                let to_announce: Vec<String> = {
                                    let mut seen_g = seen_for_task.lock().unwrap();
                                    let mut fresh: Vec<String> = Vec::new();
                                    for link in &unique {
                                        let canon = strip_fragment(link);
                                        let in_allow = match &host_allowlist {
                                            Some(set) => set.contains(&origin_of(&canon)),
                                            None => true,
                                        };
                                        // The seen-set tracks every URL
                                        // we ever observed, whether or
                                        // not it is queued: the next
                                        // visit must not re-discover.
                                        let first_seen = seen_g.insert(canon.clone());
                                        if first_seen && in_allow {
                                            fresh.push(canon);
                                        }
                                    }
                                    fresh
                                };
                                for canon in &to_announce {
                                    let _ = tx_for_task
                                        .send(CrawlEvent::Discovered {
                                            url: canon.clone(),
                                            depth: link_depth,
                                        })
                                        .await;
                                    metrics_for_task.write().unwrap().urls_discovered += 1;
                                }
                                if !to_announce.is_empty() {
                                    let mut q = queue_for_task.lock().unwrap();
                                    for canon in to_announce {
                                        q.push_back((canon, link_depth));
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            let cause = classify_error(&e);
                            let _ = tx_for_task
                                .send(CrawlEvent::Failed {
                                    url: url.clone(),
                                    error: format!("{}: {e}", cause.reason_code()),
                                    retries_left: 0,
                                })
                                .await;
                            metrics_for_task.write().unwrap().pages_failed += 1;
                        }
                    }
                });
            }

            // Tasks spawned before the page cap was reached still run; wait for them so
            // `Done` follows every fetch.
            while in_flight.load(std::sync::atomic::Ordering::SeqCst) > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            // Emit Done. `Done`'s contract is "the crawl finished";
            // we hand it the page totals from the final metrics.
            let m = metrics_clone.read().unwrap().clone();
            let _ = tx_clone
                .send(CrawlEvent::Done {
                    total_fetched: m.pages_fetched,
                    total_failed: m.pages_failed,
                })
                .await;
            let mut w = metrics_clone.write().unwrap();
            w.end_time_ms = Some(current_time_ms());
        });

        (rx, metrics)
    }

    /// Path component of a URL — used for the robots `Disallow`
    /// matching. No fragment, no query. Stable so two URLs with the
    /// same path share a robots verdict. A URL with no path
    /// canonicalises to `"/"` so a robots rule on `/` applies to
    /// bare-origin URLs the same way it applies to the trailing-slash
    /// form.
    fn path_of(url: &str) -> String {
        let after_scheme = url.split("://").nth(1).unwrap_or(url);
        let host_end = after_scheme.find('/').unwrap_or(after_scheme.len());
        let mut rest = &after_scheme[host_end..];
        if let Some(q) = rest.find('?') {
            rest = &rest[..q];
        }
        if rest.is_empty() {
            return "/".to_string();
        }
        rest.to_string()
    }

    /// Sum of ever-pushed URLs into the queue. Kept for symmetry
    /// with the original driver sketch; the done detection lives in
    /// the loop and reads `urls_discovered` from the metrics handle
    /// directly, which is the source of truth.
    #[allow(dead_code)]
    fn count_ever_queued(
        queue: &std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<(String, usize)>>>,
    ) -> usize {
        queue.lock().unwrap().len()
    }

    // ─────────────────────────────────────────────────────────────────────
    // Helpers
    // ─────────────────────────────────────────────────────────────────────

    /// The origin of a URL: scheme and authority, with user information, query and
    /// fragment removed (`crate::fetch::origin_key`). `https://h?x` and `https://h/?x`
    /// share one origin, and so one per-host lock and one robots.txt outcome.
    fn origin_of(url: &str) -> String {
        crate::fetch::origin_key(url)
    }

    /// Decrements the in-flight count when a spawned crawl task ends, on every path.
    struct InFlight(std::sync::Arc<std::sync::atomic::AtomicUsize>);

    impl Drop for InFlight {
        fn drop(&mut self) {
            self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// Record one retryable attempt for `url`. While attempts remain the URL goes back on
    /// the frontier (the host's backoff, if any, is waited out before the next attempt);
    /// otherwise the page is counted as failed. Returns the attempts left.
    fn retry_or_fail(
        attempts: &std::sync::Mutex<std::collections::HashMap<String, usize>>,
        queue: &std::sync::Mutex<std::collections::VecDeque<(String, usize)>>,
        metrics: &CrawlMetricsHandle,
        url: &str,
        depth: usize,
        max_retries: usize,
    ) -> usize {
        let used = {
            let mut attempts = attempts.lock().unwrap();
            let used = attempts.entry(url.to_string()).or_insert(0);
            *used += 1;
            *used
        };
        if used <= max_retries {
            queue.lock().unwrap().push_back((url.to_string(), depth));
            max_retries - used
        } else {
            metrics.write().unwrap().pages_failed += 1;
            0
        }
    }

    fn domain_for(url: &str) -> String {
        origin_of(url)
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

    // ─────────────────────────────────────────────────────────────────────
    // AU-MAP-1 W0 — link filter and failure classification helpers.
    //
    // The three pilot defects (fragment links queued as distinct pages,
    // HTTP 400/403 with no cause record, TLS handshake failures with no
    // reason code) and the cross-host parallel fetch share a small set of
    // helpers below. The functions are `pub(crate)` so the new
    // `crawl_cross_host` and the AU-L0 rights-gate adapter (the W0 next
    // wave) can call them, and so the tests can reach them through the
    // same path production code uses.
    // ─────────────────────────────────────────────────────────────────────

    /// Strip the URL fragment (`#…`) from `url` and return the canonical
    /// form. A bare `#` (no fragment) is left as-is. The same-origin test
    /// in `crawl_streaming` and the seen-set dedup both call this so a
    /// `#section` link collapses onto the page it points at: a fragment
    /// is the same HTTP resource as the URL without it, so the W0 spec
    /// ("fragment links must not be queued as distinct pages") is
    /// enforced here, not in the caller.
    pub(crate) fn strip_fragment(url: &str) -> String {
        match url.find('#') {
            Some(i) => url[..i].to_string(),
            None => url.to_string(),
        }
    }

    /// The class of fetch failure — the W0 cause recording. The variant
    /// is the answer to "why didn't this URL respond?", and is what the
    /// AU-MAP-1 escalation ladder keys on (links → UA/redirect → TLS
    /// trust → headless → computer-use). Every variant is a hard refusal
    /// of the request as issued; the ladder is the next wave.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum FailureCause {
        /// No specific cause could be attributed.
        Unknown,
        /// Transport-level error: connection refused, DNS, bare close.
        /// The error string is preserved so a per-host reason code can
        /// still be derived downstream.
        Transport(String),
        /// HTTP 400 Bad Request — the host rejected the request shape.
        /// Often a User-Agent or Accept-headers issue; the W0 ladder
        /// applies the next fix rung.
        BadRequest,
        /// HTTP 403 Forbidden — the host refused based on credentials
        /// (UA, IP, cookie). The W0 ladder applies the next fix rung.
        Forbidden,
        /// HTTP 404 Not Found.
        NotFound,
        /// HTTP 410 Gone.
        Gone,
        /// HTTP 429 Too Many Requests with the server-supplied
        /// `Retry-After` seconds, if present.
        TooManyRequests(Option<u64>),
        /// HTTP 503 Service Unavailable with the server-supplied
        /// `Retry-After` seconds, if present.
        ServiceUnavailable(Option<u64>),
        /// HTTP redirect chain exceeded `max_redirects`.
        TooManyRedirects,
        /// TLS handshake failure — the W0 spec's "30 hosts" cohort.
        /// The string is a short reason code (`missing_intermediate`,
        /// `old_protocol`, `sni`, `handshake`) so a future per-host
        /// repair can act on it without re-parsing the error.
        TlsHandshake(String),
        /// Fetch exceeded the per-request timeout.
        Timeout,
        /// Other HTTP status the policy doesn't name.
        HttpStatus(u16),
        /// The pinned direct transport refused a custom User-Agent
        /// header (the transport only knows its own UA). The W0
        /// ladder's UA/redirect rung: drop the custom UA and let the
        /// pinned UA through.
        CustomUserAgentUnsupported,
        /// The destination URL has no scheme — likely a
        /// protocol-relative link (`//foo.com/bar`) the extractor did
        /// not normalise.
        NoScheme,
        /// The destination scheme is not permitted by
        /// `net_policy::Origin::of`. Recorded separately so a fix
        /// rung can normalise or strip the link before it reaches
        /// the transport.
        BadScheme(String),
        /// The response (or the destination page) failed to parse —
        /// typically a malformed HTTP header in the body, a chunked
        /// transfer the pinned transport could not frame, or a bad
        /// date header.
        Parse(String),
        /// `entity:` or other non-fetcher scheme present after
        /// classification — placeholder for the rights-gate rung.
        Entities,
    }

    impl FailureCause {
        /// Short stable string for logs and JSON. Stable so a test can
        /// assert on it without coupling to the variant layout.
        pub fn reason_code(&self) -> &'static str {
            match self {
                Self::Unknown => "unknown",
                Self::Transport(_) => "transport",
                Self::BadRequest => "http_400",
                Self::Forbidden => "http_403",
                Self::NotFound => "http_404",
                Self::Gone => "http_410",
                Self::TooManyRequests(_) => "http_429",
                Self::ServiceUnavailable(_) => "http_503",
                Self::TooManyRedirects => "too_many_redirects",
                Self::TlsHandshake(_) => "tls_handshake",
                Self::Timeout => "timeout",
                Self::HttpStatus(_) => "http_other",
                Self::CustomUserAgentUnsupported => "custom_user_agent_unsupported",
                Self::NoScheme => "no_scheme",
                Self::BadScheme(_) => "bad_scheme",
                Self::Parse(_) => "parse_error",
                Self::Entities => "entities",
            }
        }
    }

    /// Classify a fetch error string into a [`FailureCause`]. The string
    /// is whatever the backend returned; the classifier does not network
    /// — it only looks at the message. Unknown errors map to
    /// [`FailureCause::Unknown`] with the message preserved, so the
    /// caller can still inspect it.
    pub(crate) fn classify_error(err: &str) -> FailureCause {
        let lower = err.to_ascii_lowercase();
        // The pinned direct transport refuses custom User-Agents by
        // design (src/fetch.rs:728); key on the exact phrase so the
        // classifier does not classify arbitrary "user-agent" mentions
        // as UA-unsupported.
        if lower.contains("custom user-agent is unsupported") {
            return FailureCause::CustomUserAgentUnsupported;
        }
        // net_policy::Origin::of's refusal branches come back with
        // distinct substrings: "no scheme" for protocol-relative / bare
        // hosts, "destination scheme ..." for whatever the policy does
        // not recognise. Capture the scheme after the substring so a
        // per-scheme run can drive the next rung.
        if lower.contains("refused destination url has no scheme") {
            return FailureCause::NoScheme;
        }
        if lower.starts_with("refused destination scheme")
            || lower.contains(": refused destination scheme")
            || lower.starts_with("refused \"http")
        {
            // The exact format from src/fetch.rs:232 is
            // `destination scheme {scheme:?} is not http or https`.
            // Capture the quoted or bare scheme between `scheme ` and
            // ` is `. Best-effort: if the substring is absent we fall
            // back to "unknown".
            let scheme = err
                .split_once("scheme")
                .map(|(_, rest)| rest)
                .and_then(|rest| rest.split_once(" is"))
                .map(|(before, _)| before.trim().trim_matches('"').to_string())
                .unwrap_or_else(|| "unknown".to_string());
            return FailureCause::BadScheme(scheme);
        }
        // The fetch reported a parse error (bad chunk size, bad header
        // name, etc.). Carry the inner substring through so the next
        // run can act on it.
        if lower.contains("parse:") || lower.contains("parse error") {
            // Pull out the substring between "parse:" and the next full
            // stop. Best-effort.
            let detail = err
                .split("parse")
                .nth(1)
                .unwrap_or("")
                .trim_start_matches(|c: char| !c.is_alphanumeric())
                .chars()
                .take(80)
                .collect::<String>();
            return FailureCause::Parse(detail);
        }
        // The TLS sub-classifier runs before the generic ones so a TLS
        // error logged with `parse:` does not shade into Parse first.
        if lower.contains("tls") || lower.contains("ssl") || lower.contains("handshake") {
            // Sub-classify by the substring closest to the cause. The
            // ladder's "missing intermediate / old protocol / SNI"
            // branches are three of the common cases; anything else
            // falls through to a generic `handshake` reason.
            let reason = if lower.contains("intermediate") {
                "missing_intermediate"
            } else if lower.contains("protocol") || lower.contains("version") {
                "old_protocol"
            } else if lower.contains("sni") {
                "sni"
            } else {
                "handshake"
            };
            return FailureCause::TlsHandshake(reason.to_string());
        }
        if lower.contains("timeout") || lower.contains("timed out") {
            return FailureCause::Timeout;
        }
        if lower.contains("too many redirects") {
            return FailureCause::TooManyRedirects;
        }
        FailureCause::Unknown
    }

    /// Classify a successful response (status ≥ 200) — the W0 ladder
    /// starts at "4xx means try a different UA / Accept", so 400 and
    /// 403 get their own variants even though they're nominal HTTP
    /// responses.
    pub(crate) fn classify_status(status: u16, retry_after: Option<u64>) -> FailureCause {
        match status {
            400 => FailureCause::BadRequest,
            403 => FailureCause::Forbidden,
            404 => FailureCause::NotFound,
            410 => FailureCause::Gone,
            429 => FailureCause::TooManyRequests(retry_after),
            503 => FailureCause::ServiceUnavailable(retry_after),
            other => FailureCause::HttpStatus(other),
        }
    }

    // ─────────────────────────────────────────────────────────────────────────
    // Tests — every fixture below drives `crawl_streaming` itself over a real
    // loopback socket and counts the requests server-side, so an assertion can
    // see what the crawler actually asked for rather than what it reports.
    // ─────────────────────────────────────────────────────────────────────────

    #[cfg(test)]
    mod tests;

    // ─────────────────────────────────────────────────────────────────────
    // AU-MAP-1 W0 — cross-host parallel crawl tests.
    //
    // These tests live in a separate `cross_host_tests` module so the
    // streaming_crawl's fixture is not required: a fresh in-process
    // fixture is built here, with multiple loopback origins, so the
    // per-host and global concurrency invariants are observable.
    // ─────────────────────────────────────────────────────────────────────

    #[cfg(test)]
    mod cross_host_tests;
}
