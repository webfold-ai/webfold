//! webfold fetch — platform-agnostic HTTP interface.
//!
//! One trait (`FetchBackend`) abstracts the network layer across
//! macOS/Linux/Windows (tokio + rustls) and Cloudflare Workers (worker::Fetch).
//! The core extraction pipeline (`to_blocks`/`render`) is pure string ops and
//! works on any platform without this module.

use std::pin::Pin;
use std::sync::Arc;

/// Platform-agnostic HTTP response.
#[derive(Debug, Clone)]
pub struct FetchResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Options for a fetch request.
#[derive(Debug, Clone, Default)]
pub struct FetchOptions {
    pub user_agent: Option<String>,
    pub proxy: Option<String>,
    pub follow_redirects: bool,
    pub max_redirects: u32,
    pub timeout_ms: u64,
    /// Minimum ms between requests to the same domain (politeness delay).
    /// The `NativeFetcher` enforces this per-domain via a tokio RwLock rate limiter.
    pub rate_limit_ms: u64,
    /// Extra headers injected on every request (for API keys, custom cookies, etc.).
    pub extra_headers: Option<Vec<(String, String)>>,
}

/// The one network operation — platform-agnostic fetch.
pub trait FetchBackend: Send + Sync {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        options: &'a FetchOptions,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>>;
}

// Convenience: wrap Arc<dyn FetchBackend> so callers pass ownership cheaply.
impl<T: FetchBackend + ?Sized> FetchBackend for Arc<T> {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        options: &'a FetchOptions,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        (**self).fetch(url, options)
    }
}

// Infallible has no values, so this is never called. Only here to satisfy
// orphan rules for default argument positions like CrawlState<B>.
impl FetchBackend for std::convert::Infallible {
    fn fetch<'a>(
        &'a self,
        _url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        unreachable!()
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// File backend — local-disk fetch for `file://` URLs, no network at all.
// ─────────────────────────────────────────────────────────────────────────────

/// Offline `FetchBackend`: serves `file://<absolute-path>` URLs straight off local disk via
/// `std::fs::read`. Exists so `CrawlIndex` (crawl/search/map — see `crawl_index.rs`) can run
/// against a saved fixture corpus with zero network calls, the same way `webfold crawl`'s
/// `gather()` already supports a plain directory of `.html` files — this is that same offline
/// affordance extended to the indexed/seeded commands (`index crawl|search|map`, and top-level
/// `search --corpus`), which previously only accepted a live URL via `NativeFetcher`.
#[cfg(feature = "native")]
#[derive(Debug, Clone, Copy, Default)]
pub struct FileFetchBackend;

#[cfg(feature = "native")]
impl FetchBackend for FileFetchBackend {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            let path = url
                .strip_prefix("file://")
                .ok_or_else(|| format!("FileFetchBackend only serves file:// URLs, got {url:?}"))?;
            std::fs::read(path)
                .map(|body| FetchResponse {
                    status: 200,
                    headers: Vec::new(),
                    body,
                })
                .map_err(|e| {
                    format!(
                        "could not read fixture file {path:?}: {e} — check the path exists under the fixture corpus"
                    )
                })
        })
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Native backend (transport::http_client::Client — pooled, redirects, cookies, retries, system-CA TLS)
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "native")]
pub mod native {
    use super::*;
    use crate::stealth::StealthConfig;
    use std::time::Duration;

    /// The native fetch backend — transport's `Client` + per-domain rate limiting + robots.txt politeness.
    ///
    /// The only bespoke pieces left vs. a plain HTTP client are the stealth browser header set
    /// and the curl shell-out for proxies.
    pub struct NativeFetcher {
        pub stealth: StealthConfig,
        rate_limit_ms: u64,
        /// Per-domain last-request instants for rate limiting.
        last_request: std::sync::RwLock<std::collections::HashMap<String, std::time::Instant>>,
        /// Per-domain politeness gates: one request inside the wait window at
        /// a time, so N concurrent tasks = `rate_limit_ms` between requests,
        /// not a burst every `rate_limit_ms` (the read-then-sleep race).
        host_gates: std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>,
        /// Parsed robots.txt cache: domain → rules.
        robots_cache: std::sync::RwLock<std::collections::HashMap<String, RobotsRules>>,
        client: transport::http_client::Client,
    }

    impl NativeFetcher {
        pub fn new() -> Self {
            Self {
                stealth: StealthConfig::new(),
                rate_limit_ms: 0,
                last_request: std::sync::RwLock::new(std::collections::HashMap::new()),
                host_gates: std::sync::Mutex::new(std::collections::HashMap::new()),
                robots_cache: std::sync::RwLock::new(std::collections::HashMap::new()),
                client: transport::http_client::Client::builder().build(),
            }
        }

        pub fn with_stealth(stealth: StealthConfig) -> Self {
            Self {
                stealth,
                rate_limit_ms: 0,
                last_request: std::sync::RwLock::new(std::collections::HashMap::new()),
                host_gates: std::sync::Mutex::new(std::collections::HashMap::new()),
                robots_cache: std::sync::RwLock::new(std::collections::HashMap::new()),
                client: transport::http_client::Client::builder().build(),
            }
        }

        /// Set minimum ms between requests to the same domain.
        pub fn with_rate_limit(mut self, ms: u64) -> Self {
            self.rate_limit_ms = ms;
            self
        }

        /// Extract the scheme+host domain from a URL.
        fn domain_for(url: &str) -> String {
            let scheme_end = url.find("://").map(|i| i + 3).unwrap_or(0);
            let rest = &url[scheme_end..];
            let host_end = rest.find('/').unwrap_or(rest.len());
            format!("{}://{}", &url[..scheme_end], &rest[..host_end])
        }

        /// Fetch and cache robots.txt for a domain. Silently fails open (unknown = allowed).
        fn ensure_robots(&self, domain: &str) {
            {
                let cache = self.robots_cache.read().unwrap();
                if cache.contains_key(domain) {
                    return;
                }
            }
            let robots_url = format!("{}/robots.txt", domain);
            let mut h = transport::http_types::HeaderMap::new();
            h.insert("User-Agent", "*");
            let rt = tokio::runtime::Handle::current();
            let resp = match rt.block_on(self.client.get(&robots_url).headers(&h).send()) {
                Ok(r) => r,
                Err(_) => return,
            };
            if resp.status().as_u16() != 200 {
                return;
            }
            let body = {
                let bytes = rt.block_on(resp.bytes());
                String::from_utf8_lossy(&bytes).into_owned()
            };
            let rules = parse_robots_txt(&body);
            let mut cache = self.robots_cache.write().unwrap();
            cache.insert(domain.to_string(), rules);
        }

        /// Check robots.txt for a URL (must be called after ensure_robots).
        fn is_allowed_by_robots(&self, url: &str) -> bool {
            let domain = Self::domain_for(url);
            let cache = self.robots_cache.read().unwrap();
            cache.get(&domain).map_or(true, |rules| rules.allows(url))
        }

        /// Wait for the politeness delay to elapse for a domain.
        async fn politeness_wait(&self, url: &str) {
            let delay_ms = self.rate_limit_ms;
            if delay_ms == 0 {
                return;
            }
            let domain = Self::domain_for(url);
            // Per-domain gate held across wait+stamp: concurrent tasks for
            // the same host queue up instead of reading the same `last`
            // instant and bursting together.
            let gate = std::sync::Arc::clone(
                self.host_gates
                    .lock()
                    .unwrap()
                    .entry(domain.clone())
                    .or_default(),
            );
            let _g = gate.lock().await;
            let wait_until = {
                let last = self.last_request.read().unwrap();
                last.get(&domain)
                    .map(|inst| *inst + Duration::from_millis(delay_ms))
            };
            if let Some(wait_until) = wait_until {
                let now = std::time::Instant::now();
                if wait_until > now {
                    tokio::time::sleep(wait_until - now).await;
                }
            }
            let mut last = self.last_request.write().unwrap();
            last.insert(domain, std::time::Instant::now());
        }
    }

    impl NativeFetcher {
        async fn fetch_inner(
            &self,
            url: &str,
            options: &FetchOptions,
        ) -> Result<FetchResponse, String> {
            let rate_limit_ms = options.rate_limit_ms.max(self.rate_limit_ms);

            // Politeness: check robots.txt and enforce per-domain delay
            if rate_limit_ms > 0 {
                let domain = Self::domain_for(url);
                // ensure_robots sync-blocks on the pooled client; from the
                // async path that needs block_in_place (Runtime::new is
                // multi-thread) or Handle::current().block_on panics.
                let _ = tokio::task::block_in_place(|| self.ensure_robots(&domain));
                if !self.is_allowed_by_robots(url) {
                    return Err(format!("blocked by robots.txt: {url}"));
                }
                self.politeness_wait(url).await;
            }

            let ua = options
                .user_agent
                .clone()
                .unwrap_or_else(|| concat!("webfold/", env!("CARGO_PKG_VERSION")).to_string());

            if let Some(proxy) = &options.proxy {
                return proxy_fetch(url, &ua, proxy);
            }

            // Reuse the pooled `self.client` for the common case (default redirect policy).
            // The transport crate's keepalive connection pool sits behind `Client`, keyed by
            // `Arc<ClientInner>` — the same identity the underlying `connect()` consults when
            // looking for an idle pooled socket, so reusing this Client across calls lets pooled
            // connections actually persist between them. For non-default redirect policies
            // (custom `follow_redirects`/`max_redirects`, which are client-level in transport)
            // we lazily build a dedicated client and cache it process-wide.
            let redirect_key = (options.follow_redirects, options.max_redirects as usize);
            let client: transport::http_client::Client = if redirect_key == (true, 10) {
                self.client.clone()
            } else {
                static CLIENT_CACHE: std::sync::OnceLock<
                    std::sync::Mutex<
                        std::collections::HashMap<(bool, usize), transport::http_client::Client>,
                    >,
                > = std::sync::OnceLock::new();
                let cache = CLIENT_CACHE
                    .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
                let mut guard = cache.lock().expect("client cache poisoned");
                guard
                    .entry(redirect_key)
                    .or_insert_with(|| {
                        let mut builder = transport::http_client::Client::builder();
                        if !options.follow_redirects {
                            builder = builder.redirect(false);
                        }
                        if options.max_redirects > 0 {
                            builder = builder.max_redirects(options.max_redirects.max(1) as usize);
                        }
                        builder.build()
                    })
                    .clone()
            };

            let mut headers = transport::http_types::HeaderMap::new();
            headers.insert("User-Agent", ua.as_str());
            headers.insert(
                "Accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8",
            );
            headers.insert("Accept-Encoding", "identity");
            headers.insert("Accept-Language", "en-US,en;q=0.9");
            headers.insert("Cache-Control", "no-cache");
            headers.insert("Pragma", "no-cache");
            headers.insert("Upgrade-Insecure-Requests", "1");
            if let Some(extra) = &options.extra_headers {
                for (k, v) in extra {
                    headers.insert(k.as_str(), v.as_str());
                }
            }
            if self.stealth.is_enabled() {
                let v = self.stealth.chrome_major;
                headers.insert(
                    "sec-ch-ua",
                    format!(
                        "\"Chromium\";v=\"{v}\", \"Google Chrome\";v=\"{v}\", \"Not=A?Brand\";v=\"24\""
                    ),
                );
                headers.insert("sec-ch-ua-mobile", "?0");
                headers.insert(
                    "sec-ch-ua-platform",
                    format!("\"{}\"", chrome_platform_name(&self.stealth.platform)),
                );
                headers.insert("Sec-Fetch-Dest", "document");
                headers.insert("Sec-Fetch-Mode", "navigate");
                headers.insert("Sec-Fetch-Site", "none");
                headers.insert("Sec-Fetch-User", "?1");
            }

            let resp = tokio::time::timeout(
                Duration::from_millis(options.timeout_ms.max(30_000)),
                client.get(url).headers(&headers).send(),
            )
            .await
            .map_err(|_| format!("request timeout: {url}"))?
            .map_err(|e| format!("request {url}: {e}"))?;

            let status = resp.status().as_u16();
            let resp_headers: Vec<(String, String)> = resp
                .headers()
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
                .collect();
            let body = resp.bytes().await;
            Ok(FetchResponse {
                status,
                headers: resp_headers,
                body,
            })
        }
    }

    impl FetchBackend for NativeFetcher {
        fn fetch<'a>(
            &'a self,
            url: &'a str,
            options: &'a FetchOptions,
        ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>>
        {
            Box::pin(self.fetch_inner(url, options))
        }
    }

    // ─────────────────────────────────────────────────────────────────────────
    // robots.txt parsing
    // ─────────────────────────────────────────────────────────────────────────

    /// Parsed robots.txt rules for one domain.
    #[derive(Default)]
    struct RobotsRules {
        disallow: Vec<String>,
        allow: Vec<String>,
    }

    impl RobotsRules {
        /// Returns true if the URL is allowed.
        fn allows(&self, url: &str) -> bool {
            // Check allow rules first (more specific)
            for pattern in &self.allow {
                if url_matches_glob(url, pattern) {
                    return true;
                }
            }
            for pattern in &self.disallow {
                if url_matches_glob(url, pattern) {
                    return false;
                }
            }
            true
        }
    }

    /// Simple glob matching: * at end matches anything, ? matches single char.
    fn url_matches_glob(url: &str, pattern: &str) -> bool {
        let pattern = pattern.trim();
        if pattern.is_empty() || pattern == "/" {
            return true;
        }
        let pattern = pattern.trim_end_matches('*');
        pattern.is_empty() || url.starts_with(pattern)
    }

    /// Parse robots.txt body. Only User-agent: * rules are honoured.
    fn parse_robots_txt(body: &str) -> RobotsRules {
        let mut rules = RobotsRules::default();
        let mut current_agent: Option<String> = None;

        for line in body.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = line.split_once(':') {
                let key = key.trim().to_lowercase();
                let value = value.trim();
                match key.as_str() {
                    "user-agent" | "useragent" => {
                        current_agent = Some(value.to_lowercase());
                    }
                    "disallow" => {
                        if current_agent.as_deref() == Some("*") || current_agent.is_none() {
                            if !value.is_empty() {
                                rules.disallow.push(value.to_string());
                            }
                        }
                    }
                    "allow" => {
                        if current_agent.as_deref() == Some("*") || current_agent.is_none() {
                            rules.allow.push(value.to_string());
                        }
                    }
                    _ => {}
                }
            }
        }
        rules
    }

    fn proxy_fetch(url: &str, ua: &str, proxy: &str) -> Result<FetchResponse, String> {
        let output = std::process::Command::new("curl")
            .args(["-sL", "--max-time", "30", "-x", proxy, "-A", ua, url])
            .output()
            .map_err(|e| format!("curl: {e}"))?;
        if output.status.success() {
            Ok(FetchResponse {
                status: 200,
                headers: vec![],
                body: output.stdout,
            })
        } else {
            Err(format!(
                "curl exit {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    }

    fn chrome_platform_name(platform: &str) -> &str {
        match platform {
            "Win32" | "Windows" => "Windows",
            "MacIntel" | "Mac" => "macOS",
            _ => "Linux",
        }
    }
}
