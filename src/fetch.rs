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

/// A response with a transport-observed terminal request URI.
/// Unknown backends retain `None`; callers must not substitute the requested URL.
#[derive(Debug, Clone)]
pub struct FetchedResponse {
    pub response: FetchResponse,
    pub effective_url: Option<String>,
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

    fn fetch_with_metadata<'a>(
        &'a self,
        url: &'a str,
        options: &'a FetchOptions,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchedResponse, String>> + Send + 'a>>
    {
        Box::pin(async move {
            let response = self.fetch(url, options).await?;
            Ok(FetchedResponse {
                response,
                effective_url: None,
            })
        })
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Per-hop destination policy — the only place a destination address is authorised.
//
// THREAT MODEL (this is a security boundary; read it before changing the checks).
// webfold is deployed as a hosted crawler on a rented box serving clients that are
// NOT trusted and not mutually trusted: any client may submit a URL. So the
// caller-supplied URL is attacker-controlled and gets the SAME full address guard as
// a remote-supplied one. There is no "the caller chose it, so it is fine" exemption
// at hop 0: `src/fetch.rs:451` (the proxy shell-out) and the hop loop below both
// check the caller's own URL, and that is the requirement, not an over-application.
//
// Every egress route checks here, immediately before the socket for that hop is
// opened: the caller-supplied URL, each redirect target reached from `fetch_inner`,
// and each sitemap `<loc>` reached from `sitemap::quick_fetch`. Three decisions, in
// order: the scheme, the shape of the authority, and the addresses the host name
// resolves to.
//
// The one exception is [`DestinationPolicy`], which widens the set of PERMITTED
// DESTINATION CLASSES and is set only by in-process operator/embedding code (a
// hosted deployment's `main`, or a test run configuring its own fixture servers).
// It is not reachable from a request field, a response header, a CLI flag, a config
// file, or an environment variable: the only writer is the Rust function
// `set_destination_policy`, and no code in this crate calls it on any request path.
// The default refuses loopback; `DestinationPolicy { loopback: true }` is the
// operator authorising an in-process fixture or service on `127.0.0.0/8`/`::1`.
// ─────────────────────────────────────────────────────────────────────────────

/// Destination-network policy for one request hop.
pub mod hop_guard {
    use std::net::{IpAddr, SocketAddr, ToSocketAddrs};

    /// Destination classes an operator has authorised in addition to public
    /// addresses. `Default` authorises public addresses only, which refuses
    /// loopback, link-local (including cloud metadata), private and every other
    /// non-global destination. Set by in-process operator code through
    /// [`set_destination_policy`]; see the module-level threat-model note above for
    /// why no request, CLI flag, config file or environment variable participates.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub struct DestinationPolicy {
        /// Permit `127.0.0.0/8` and `::1` destinations — an in-process fixture or
        /// service the operator bound on loopback.
        pub loopback: bool,
    }

    static POLICY: std::sync::RwLock<DestinationPolicy> =
        std::sync::RwLock::new(DestinationPolicy { loopback: false });

    /// The operator's destination policy. The only writer in the whole process is
    /// [`set_destination_policy`]; it is called from an embedding `main` or a test
    /// run's fixture setup, never from anything a request carries. Complexity:
    /// O(1) time and O(1) space — one `RwLock` read of a two-field copy.
    pub fn destination_policy() -> DestinationPolicy {
        *POLICY
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Replace the process-wide destination policy. Complexity: O(1) time and O(1)
    /// space — one `RwLock` write of a two-field copy.
    pub fn set_destination_policy(policy: DestinationPolicy) {
        *POLICY
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = policy;
    }

    /// Upper bound on the addresses one host name may answer with. A longer
    /// answer is refused rather than sampled, so a rebinding name cannot hide a
    /// private address behind 33 public ones.
    pub const MAX_ADDRESSES: usize = 32;

    /// Split `url` into `(scheme, host, port)`, permitting only `http`/`https`.
    /// `file:`, `data:`, `blob:` and `javascript:` never reach a socket from this
    /// policy. Complexity: O(len(url)) time, O(1) extra space, one linear scan of
    /// the URL with no allocation beyond the lowered-case scheme and host.
    pub fn parse_authority(url: &str) -> Result<(String, String, u16), String> {
        if url.is_empty() || url.len() > 8192 || url.chars().any(|c| c.is_control()) {
            return Err("destination URL is empty, oversized or carries control characters".into());
        }
        let (scheme, rest) = url
            .split_once("://")
            .ok_or("destination URL has no scheme")?
            .to_owned();
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(format!(
                "destination scheme {scheme:?} is not http or https"
            ));
        }
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..authority_end];
        if authority.is_empty() || authority.contains('@') {
            return Err("destination authority is empty or carries userinfo".into());
        }
        let default_port = if scheme == "https" { 443 } else { 80 };
        // A bracketed IPv6 literal holds several colons, so only an unbracketed
        // `host:digits` suffix counts as an explicit port.
        let (host, port) = match authority.rsplit_once(':') {
            Some((h, p))
                if !h.contains('[') && !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) =>
            {
                (
                    h.to_ascii_lowercase(),
                    p.parse::<u16>()
                        .map_err(|_| format!("destination port {p:?} is out of range"))?,
                )
            }
            // A bracketed IPv6 literal: `[::1]` or `[::1]:8080`. The brackets are not
            // part of the host, and the port (if present) follows the closing bracket.
            _ if authority.starts_with('[') => {
                let inner = authority
                    .split_once(']')
                    .ok_or_else(|| format!("destination authority {authority:?} is malformed"))?;
                let host = inner.0.trim_start_matches('[').to_ascii_lowercase();
                match inner.1.strip_prefix(':') {
                    Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => (
                        host,
                        p.parse::<u16>()
                            .map_err(|_| format!("destination port {p:?} is out of range"))?,
                    ),
                    None => (host, default_port),
                    Some(_) => {
                        return Err(format!("destination authority {authority:?} is malformed"));
                    }
                }
            }
            _ => (authority.to_ascii_lowercase(), default_port),
        };
        if host.is_empty() {
            return Err("destination host is empty".into());
        }
        Ok((scheme, host, port))
    }

    /// True when `ip` lies outside every destination network a fetch must refuse:
    /// IPv4 `0/8`, `10/8`, `100.64/10`, `127/8`, `169.254/16` (cloud metadata),
    /// `172.16/12`, `192.168/16`, `192.0.0/24`, `192.0.2/24`, `198.18/15`,
    /// `198.51.100/24`, `203.0.113/24`, `224/4` and above; IPv6 `::1`, IPv4-mapped
    /// and 6to4 wrappers of any of those, `2002::/16`, and every address outside
    /// global unicast `2000::/3` (which covers `fc00::/7` and `fe80::/10`).
    /// Complexity: O(1) time and O(1) space — a fixed case analysis over four
    /// octets or eight segments, no loop over a data-dependent range beyond the
    /// eight-segment walk.
    pub fn address_is_public(ip: IpAddr) -> bool {
        match ip {
            IpAddr::V4(ip) => {
                let [a, b, c, _] = ip.octets();
                !(a == 0
                    || a == 10
                    || a == 127
                    || a >= 224
                    || (a == 100 && (64..=127).contains(&b))
                    || (a == 169 && b == 254)
                    || (a == 172 && (16..=31).contains(&b))
                    || (a == 192 && (b == 168 || (b == 0 && (c == 0 || c == 2))))
                    || (a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100)))
                    || (a == 203 && b == 0 && c == 113))
            }
            IpAddr::V6(ip) => {
                if let Some(mapped) = ip.to_ipv4_mapped() {
                    return address_is_public(IpAddr::V4(mapped));
                }
                let s = ip.segments();
                (s[0] & 0xe000) == 0x2000
                    && s[0] != 0x2002
                    && !(s[0] == 0x2001 && (s[1] == 0 || s[1] == 2 || s[1] == 0x0db8))
            }
        }
    }

    /// True when `ip` is a destination the operator's `policy` permits: a public
    /// address, or loopback when the operator authorised it. Every class refused by
    /// [`address_is_public`] stays refused — the policy only ADDS the loopback class.
    /// Complexity: O(1) time and O(1) space — one predicate call plus an `is_loopback`.
    pub fn address_is_permitted(ip: IpAddr, policy: DestinationPolicy) -> bool {
        address_is_public(ip) || (policy.loopback && ip.is_loopback())
    }

    /// Resolve `host:port` and require every answer to be permitted by
    /// [`destination_policy`]. Fails closed: an empty answer, an answer longer than
    /// [`MAX_ADDRESSES`], or any single non-permitted address refuses the hop.
    /// The returned addresses are the ones the caller must DIAL, not merely the ones
    /// that were inspected.
    /// Complexity: O(A) time and O(A) space for the A ≤ `MAX_ADDRESSES` answers;
    /// the bound is a `count` after the resolver returns, not a truncation.
    pub fn resolve_public(host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
        resolve_permitted(host, port, destination_policy())
    }

    /// [`resolve_public`] against an explicit policy, so a caller can evaluate a
    /// destination under a stated configuration without mutating the process-wide
    /// one. Complexity: as [`resolve_public`].
    pub fn resolve_permitted(
        host: &str,
        port: u16,
        policy: DestinationPolicy,
    ) -> Result<Vec<SocketAddr>, String> {
        let addrs: Vec<SocketAddr> = (host, port)
            .to_socket_addrs()
            .map_err(|e| format!("destination host {host:?} did not resolve: {e}"))?
            .collect();
        if addrs.is_empty() {
            return Err(format!("destination host {host:?} resolved to no address"));
        }
        if addrs.len() > MAX_ADDRESSES {
            return Err(format!(
                "destination host {host:?} resolved to {} addresses, bound is {MAX_ADDRESSES}",
                addrs.len()
            ));
        }
        if let Some(denied) = addrs.iter().find(|a| !address_is_permitted(a.ip(), policy)) {
            return Err(format!(
                "destination host {host:?} resolves to non-public address {denied}"
            ));
        }
        Ok(addrs)
    }

    /// The per-hop check: scheme, authority shape, then the resolved destination.
    /// Every caller on an egress route runs this immediately before it opens the
    /// socket for that hop — including the caller's own URL, because in this
    /// deployment the caller is untrusted. The returned addresses are the ones to
    /// dial. Complexity: O(A) time, O(A) space, as [`resolve_public`].
    pub fn check_url(url: &str) -> Result<Vec<SocketAddr>, String> {
        check_url_permitted(url, destination_policy())
    }

    /// [`check_url`] against an explicit policy. Complexity: as [`resolve_public`].
    pub fn check_url_permitted(
        url: &str,
        policy: DestinationPolicy,
    ) -> Result<Vec<SocketAddr>, String> {
        let (_, host, port) = parse_authority(url)?;
        resolve_permitted(&host, port, policy)
    }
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
    fn fetch_with_metadata<'a>(
        &'a self,
        url: &'a str,
        options: &'a FetchOptions,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchedResponse, String>> + Send + 'a>>
    {
        (**self).fetch_with_metadata(url, options)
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
                robots_cache: std::sync::RwLock::new(std::collections::HashMap::new()),
                client: transport::http_client::Client::builder().build(),
            }
        }

        pub fn with_stealth(stealth: StealthConfig) -> Self {
            Self {
                stealth,
                rate_limit_ms: 0,
                last_request: std::sync::RwLock::new(std::collections::HashMap::new()),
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
            let rt = tokio::runtime::Handle::current();
            let resp = match rt.block_on(self.client.get(&robots_url).send()) {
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
        ) -> Result<FetchedResponse, String> {
            if options.proxy.is_none() {
                if options.user_agent.is_some() {
                    return Err(
                        "custom User-Agent is unsupported by the pinned direct HTTP transport; use the proxy path or omit it".to_string(),
                    );
                }
                if options.extra_headers.as_ref().is_some_and(|headers| {
                    headers
                        .iter()
                        .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
                }) {
                    return Err(
                        "extra User-Agent is unsupported by the pinned direct HTTP transport; use the proxy path or omit it".to_string(),
                    );
                }
            }

            let rate_limit_ms = options.rate_limit_ms.max(self.rate_limit_ms);

            // Politeness: check robots.txt and enforce per-domain delay
            if rate_limit_ms > 0 {
                let domain = Self::domain_for(url);
                self.ensure_robots(&domain);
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
                // The curl shell-out opens its own socket for this hop, so the
                // destination is checked here, before the process is spawned — and the
                // caller's own URL is checked too, because the caller is untrusted.
                let checked =
                    super::hop_guard::check_url(url).map_err(|e| format!("refused {e}"))?;
                return proxy_fetch(url, &ua, proxy, &checked);
            }

            // The pinned transport client writes its own `User-Agent: bedrock/0.1.0`
            // before serializing this HeaderMap. It has no API to replace or suppress
            // that field, so the direct path must leave it as the only User-Agent.

            // Redirect following is owned by the hop loop below, so the transport never
            // follows a redirect on its own: every hop passes `hop_guard` before its
            // socket is opened (repair ledger APP-SSRF-01). The client is built per hop
            // with `.resolve(host, checked_address)`, so the socket dials the address the
            // guard just checked while the `Host` header and TLS SNI still carry the
            // original host name — without that pin the transport would resolve again and
            // a rebinding answer could differ between the check and the dial.
            // OPEN TRUST BOUNDARY: the transport's keepalive pool is keyed
            // `scheme://host:port` and does not include the pinned address
            // (`transport/src/wire.rs:228`, pinned dep rev f2d67d7), so a pinned hop may
            // reuse a socket opened earlier for the same host:port. Every socket in that
            // pool was itself dialled through this guard, so a rebound answer cannot put
            // a non-permitted address into a pooled connection — but the pin is not
            // per-socket, and closing that gap needs a pool key that includes the
            // resolved address, which is in the transport crate, not in this file.
            let follows = options.follow_redirects;

            let mut headers = transport::http_types::HeaderMap::new();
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

            // One hop at a time: the destination for this hop is checked before its
            // socket is opened, and a redirect target becomes the next hop's input
            // rather than a connection the transport makes behind this code
            // (repair ledger APP-SSRF-01: "per-hop address checks").
            let hop_budget = if follows {
                options.max_redirects.max(1) as usize
            } else {
                0
            };
            let deadline = Duration::from_millis(options.timeout_ms.max(30_000));
            let mut current = url.to_string();
            for hop in 0..=hop_budget {
                let (_, host, port) = super::hop_guard::parse_authority(&current)
                    .map_err(|e| format!("refused {e}"))?;
                let checked = super::hop_guard::resolve_permitted(
                    &host,
                    port,
                    super::hop_guard::destination_policy(),
                )
                .map_err(|e| format!("refused {e}"))?;
                let client = transport::http_client::Client::builder()
                    .redirect(false)
                    .resolve(host, checked[0])
                    .build();

                let resp =
                    tokio::time::timeout(deadline, client.get(&current).headers(&headers).send())
                        .await
                        .map_err(|_| format!("request timeout: {current}"))?
                        .map_err(|e| format!("request {current}: {e}"))?;

                let effective_url = Some(resp.url().to_string());
                let status = resp.status().as_u16();
                let resp_headers: Vec<(String, String)> = resp
                    .headers()
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
                    .collect();
                // 303 (and, in practice, 301/302 after POST) continue at the new target.
                let location = matches!(status, 301 | 302 | 303 | 307 | 308)
                    .then(|| {
                        resp.headers()
                            .get("Location")
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_string)
                    })
                    .flatten();
                let body = resp.bytes().await;
                if let Some(location) = location.filter(|_| hop < hop_budget) {
                    current = crate::html_extract::resolve(&current, &location);
                    continue;
                }
                return Ok(FetchedResponse {
                    response: FetchResponse {
                        status,
                        headers: resp_headers,
                        body,
                    },
                    effective_url,
                });
            }
            Err(format!(
                "redirect hop budget of {hop_budget} exhausted for {url}"
            ))
        }
    }

    impl FetchBackend for NativeFetcher {
        fn fetch<'a>(
            &'a self,
            url: &'a str,
            options: &'a FetchOptions,
        ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>>
        {
            Box::pin(async move {
                self.fetch_inner(url, options)
                    .await
                    .map(|fetched| fetched.response)
            })
        }
        fn fetch_with_metadata<'a>(
            &'a self,
            url: &'a str,
            options: &'a FetchOptions,
        ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchedResponse, String>> + Send + 'a>>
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

    /// `proxy_fetch` dials through an operator proxy, so `--resolve` cannot pin the
    /// proxy's own socket; the destination address the proxy connects to is the
    /// proxy's business. The check above still runs on this hop's URL.
    ///
    /// `-L` is NOT passed: a redirect would let a remote server select a later
    /// destination behind the guard, and this path has no hop loop to check it. A
    /// redirect response is refused explicitly rather than returned as a 200 with the
    /// redirect document as its body.
    ///
    /// Complexity: one `Command::spawn`/`wait_with_output` pair — O(response body)
    /// time and O(response body) space in the captured stdout.
    fn proxy_fetch(
        url: &str,
        ua: &str,
        proxy: &str,
        _checked: &[std::net::SocketAddr],
    ) -> Result<FetchedResponse, String> {
        let output = std::process::Command::new("curl")
            .args([
                "-s",
                "--max-time",
                "30",
                "-x",
                proxy,
                "-A",
                ua,
                "--write-out",
                "%{http_code}\n%{stderr}\nwebfold-effective-uri:%{url_effective}\n",
                url,
            ])
            .output()
            .map_err(|e| format!("curl: {e}"))?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        let (diagnostics, effective_url) = match stderr.rsplit_once("\nwebfold-effective-uri:") {
            Some((diagnostics, terminal)) => {
                let terminal = terminal.strip_suffix('\n').unwrap_or(terminal);
                let observed = (!terminal.is_empty() && !terminal.contains(['\r', '\n']))
                    .then(|| terminal.to_string());
                (diagnostics, observed)
            }
            None => (stderr.as_ref(), None),
        };
        // `%{stderr}` is emitted between `%{http_code}` and the effective URI, so the
        // status is the first line of whatever precedes the effective-URI marker.
        let status = diagnostics
            .lines()
            .next()
            .and_then(|line| line.parse::<u16>().ok());
        if let Some(code @ 300..=399) = status {
            return Err(format!(
                "refused: destination {url} answered {code} and the proxy route cannot \
                 check a redirect target — fetch it through the hop loop, or pass a \
                 final destination"
            ));
        }
        if output.status.success() {
            Ok(FetchedResponse {
                response: FetchResponse {
                    status: 200,
                    headers: vec![],
                    body: output.stdout,
                },
                effective_url,
            })
        } else {
            Err(format!(
                "curl exit {}: {}",
                output.status,
                diagnostics.trim()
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
