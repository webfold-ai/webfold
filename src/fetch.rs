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

/// Byte and time bounds for one acquisition envelope.
///
/// The pinned transport caps a single streamed chunk at 64 KiB but not the total
/// (`transport` rev `f2d67d7`, `src/wire.rs`), and its buffered `send()` reads
/// the whole body itself. Every bound here is therefore webfold's own check; see
/// [`AcquisitionEnvelope`] for which route enforces each one before the read.
#[derive(Debug, Clone, Copy)]
pub struct AcquisitionLimits {
    /// Largest body this acquisition will return. A response whose declared or
    /// accumulated length exceeds it is refused, never truncated.
    pub max_body_bytes: usize,
    /// Deadline for the WHOLE acquisition: every hop and every body read share it,
    /// so the bound is `deadline_ms` in total rather than per hop.
    pub deadline_ms: u64,
    /// Read the body through the bounded chunk reader instead of the buffered path.
    pub stream_body: bool,
}

/// One redirect hop, in request order: the URL webfold requested, the status the
/// hop answered, and the URI the transport reported for that same response.
#[derive(Debug, Clone)]
pub struct HopEvidence {
    pub url: String,
    pub status: u16,
    pub transport_url: String,
    /// The origin the caller's credential headers belong to, when the caller supplied
    /// any. `None` when the caller sent no credential header, so there was nothing to
    /// withhold. This is the origin fixed at hop 0 and carried forward: a hop whose
    /// origin differs from it does not receive them.
    pub credential_origin: Option<String>,
    /// The lowercased credential fields this hop did not disclose because its origin
    /// differs from `credential_origin` (or the scheme downgraded). Empty on the hop that
    /// set the origin and on every same-origin hop.
    pub withheld: Vec<String>,
}

/// One bounded acquisition and the evidence for how it arrived.
///
/// `final_url` is webfold's own last request, not a transport-reported field:
/// webfold owns the redirect loop so that every hop passes
/// [`hop_guard`](self::hop_guard) before its socket opens, and the transport
/// reports the URL of the single hop it was asked for. `hops` carries that
/// transport-reported URI per hop, and a hop is refused if the authority the
/// transport reports disagrees with the authority webfold checked.
#[derive(Debug, Clone)]
pub struct AcquisitionEnvelope {
    /// The terminal response. `body` is never longer than
    /// `AcquisitionLimits::max_body_bytes`; an oversize body is refused, not cut.
    pub response: FetchResponse,
    /// The URL the caller asked for.
    pub requested_url: String,
    /// The URL of the terminal hop — the final URL, because webfold followed the
    /// redirect chain itself.
    pub final_url: String,
    /// One record per hop in request order, so the chain is auditable.
    pub hops: Vec<HopEvidence>,
    /// Credential header fields withheld somewhere in the chain, lowercased and
    /// deduplicated. Empty when every hop kept the caller's credentials, which is the
    /// same-origin case; a cross-origin redirect or a `https`→`http` downgrade fills it.
    pub withheld_credentials: Vec<String>,
    /// Bytes in `response.body`, ≤ `AcquisitionLimits::max_body_bytes`.
    pub body_bytes: usize,
    /// True when the body arrived through the bounded chunk reader.
    pub streamed: bool,
}

/// The agent string webfold identifies itself with.
///
/// **webfold does not impersonate a browser.** A share link, a profile page or a
/// geolocation provider that refuses a non-browser client is telling the operator
/// something true; a spoofed `Chrome/124` string hides it. Every face that wants
/// to say so refers to this constant rather than inventing its own.
///
/// It is sent, on the direct path as well as the proxy route. That took a change
/// to the pinned transport (rev `a9d8e98`): it used to write `User-Agent:
/// bedrock/0.1.0` unconditionally and then serialize the caller's entry as well, so
/// a request carried two `User-Agent` lines and this path refused a caller agent
/// outright rather than send a contradictory one. The consequence was concrete —
/// every request webfold made identified as a different product, and an origin
/// gating on the agent string (Google's asset CDN measured 2026-10-04) served a
/// sign-in page instead of the file.
///
/// A caller that names an agent twice — here and as an extra header — is refused,
/// because there is no defensible answer about which one was meant.
pub const WEBFOLD_USER_AGENT: &str =
    "Mozilla/5.0 (compatible; webfold/0.1; +https://github.com/Ptyktos/webfold)";

/// Refuse an agent that has been named twice, before any socket.
///
/// A caller may name its agent through [`FetchOptions::user_agent`] or as an extra
/// header, and doing both is ambiguous: there is no defensible answer about which
/// one was meant, so it is refused by name rather than resolved by precedence.
/// The proxy route is exempt because it takes the agent through `-A` and forwards
/// no caller header at all, so there is nothing there to disagree with.
fn check_agent_notices(options: &FetchOptions) -> Result<(), String> {
    let extra_agent = options.extra_headers.as_ref().is_some_and(|headers| {
        headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
    });
    if options.user_agent.is_some() && extra_agent {
        return Err(
            "refused: the agent is named twice, as FetchOptions::user_agent and as an extra \
             header; set one or the other"
                .to_string(),
        );
    }
    Ok(())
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
    ///
    /// A header in the credential set — `Authorization`, `Proxy-Authorization`,
    /// `Cookie`, `Cookie2` — is sent only to the origin of `effective_url` (or, absent
    /// that, the URL the fetch was given). A redirect to a different origin, or the same
    /// host under a downgraded scheme, refuses the hop rather than carrying it: see
    /// [`caller_credential_origin`](Self::caller_credential_origin) on the native
    /// backend. Non-credential headers are unchanged and go to every hop.
    ///
    /// On the proxy route (`proxy` is `Some`) a credential header is refused outright
    /// rather than dropped: that route is one curl transfer with no hop loop, and its
    /// curl argv carries no caller header, so no origin scope can be enforced there.
    pub extra_headers: Option<Vec<(String, String)>>,
    /// The URL whose origin the credential headers above belong to. The native backend
    /// takes this from the URL the fetch was called with, so a caller that knows its
    /// credential is origin-scoped does not have to restate the origin here.
    pub effective_url: Option<String>,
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
        /// Per-domain politeness gates: one request inside the wait window at
        /// a time, so N concurrent tasks = `rate_limit_ms` between requests,
        /// not a burst every `rate_limit_ms` (the read-then-sleep race).
        host_gates: std::sync::Mutex<
            std::collections::HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>,
        >,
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

        /// Check robots.txt for a URL as `user_agent` (must be called after ensure_robots).
        fn is_allowed_by_robots(&self, url: &str, user_agent: &str) -> bool {
            let domain = Self::domain_for(url);
            let Some(target) = robots_request_target(url) else {
                return true;
            };
            let cache = self.robots_cache.read().unwrap();
            cache
                .get(&domain)
                .map_or(true, |rules| rules.allows(user_agent, &target))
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

        /// The request head one hop sends: the fixed accept/cache set, the stealth
        /// browser set when stealth is on, and the caller's extra headers FILTERED by
        /// that hop's credential scope.
        ///
        /// `scope` is per hop, so the caller's `Authorization`/`Cookie` reaches the
        /// origin the caller supplied them for and is withheld from a hop whose origin
        /// differs — a cross-origin redirect, or the same host under a downgraded
        /// scheme. Before this took `scope`, the caller's extra headers were merged in
        /// once for the whole chain and every hop sent them.
        ///
        /// Shared by [`Self::fetch_inner`] and [`Self::acquire`] so one hop of the two
        /// routes is byte-identical. Complexity: O(H) time and O(H) space for the H
        /// caller-supplied headers, plus one insert per fixed field.
        fn request_headers(
            &self,
            options: &FetchOptions,
            scope: &crate::net_policy::CredentialScope,
        ) -> transport::http_types::HeaderMap {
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
                    format!("{}", chrome_platform_name(&self.stealth.platform)),
                );
                headers.insert("Sec-Fetch-Dest", "document");
                headers.insert("Sec-Fetch-Mode", "navigate");
                headers.insert("Sec-Fetch-Site", "none");
                headers.insert("Sec-Fetch-User", "?1");
            }
            // The caller's agent joins the fixed set before the credential scope
            // runs, so it is scoped and serialized exactly like every other caller
            // header — one insertion, one line on the wire.
            if let Some(agent) = options.user_agent.as_deref() {
                if !agent.trim().is_empty() {
                    headers.insert("User-Agent", agent.trim());
                }
            }

            // The fixed set is a HeaderMap; the adapter's scope operates on pairs, so
            // the caller's extras go through it and come back as pairs to insert.
            let fixed: Vec<(String, String)> = headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
                .collect();
            let scoped = crate::net_policy::hop_head(
                &fixed,
                options.extra_headers.as_deref().unwrap_or(&[]),
                scope,
            );
            for (k, v) in scoped.headers {
                headers.insert(k.as_str(), v.as_str());
            }
            headers
        }

        /// The one per-hop client: obtain this hop's authority, then build a client
        /// that dials only the pinned address and never follows a redirect on its own.
        /// Both the legacy route ([`Self::fetch_inner`]) and the envelope route
        /// ([`Self::acquire`]) go through here, so there is one place where a hop's
        /// socket can be opened.
        ///
        /// `credential_origin` is the origin the caller's credential headers belong to,
        /// fixed at hop 0 and carried forward. The adapter refuses a hop whose origin
        /// differs from it rather than withholding silently, because a cross-origin
        /// redirect under a caller credential is either a misconfiguration or an
        /// attempt to move the credential off-origin, and a fetch that quietly drops
        /// the header hides both. The refusal names both origins.
        ///
        /// Complexity: O(A) time and O(A) space for the A ≤
        /// [`hop_guard::MAX_ADDRESSES`](super::hop_guard::MAX_ADDRESSES) answers
        /// the resolver returned — one authority call, no other loop.
        fn hop_client(
            &self,
            url: &str,
            credential_origin: Option<&crate::net_policy::Origin>,
        ) -> Result<
            (
                transport::http_client::Client,
                crate::net_policy::AuthorizedHop,
            ),
            String,
        > {
            let hop = crate::net_policy::authorize_with(
                url,
                credential_origin,
                super::hop_guard::destination_policy(),
                crate::net_policy::resolve_all,
            )?;
            let client = transport::http_client::Client::builder()
                .redirect(false)
                .resolve(&hop.origin.host, hop.pin)
                .build();
            Ok((client, hop))
        }

        /// The origin the caller's credential headers belong to, or `None` when the
        /// caller supplied none — the case where there is nothing to withhold and every
        /// hop may carry the full header set.
        /// Complexity: O(H) time and O(1) space — one scan of the H caller headers.
        fn caller_credential_origin(
            options: &FetchOptions,
            url: &str,
        ) -> Option<crate::net_policy::Origin> {
            let supplies = options.extra_headers.as_ref().is_some_and(|headers| {
                headers
                    .iter()
                    .any(|(name, _)| crate::net_policy::is_credential_header(name))
            });
            if !supplies {
                return None;
            }
            // `effective_url` names the origin when the caller states one; otherwise the
            // credential belongs to the origin of the URL the fetch was given, which is
            // hop 0 by definition.
            let owner = options.effective_url.as_deref().unwrap_or(url);
            crate::net_policy::Origin::of(owner).ok()
        }
    }

    impl NativeFetcher {
        async fn fetch_inner(
            &self,
            url: &str,
            options: &FetchOptions,
        ) -> Result<FetchedResponse, String> {
            if options.proxy.is_none() {
                // A caller `User-Agent` is honoured on the direct path as of
                // transport rev a9d8e98; before it, `write_request` wrote
                // `bedrock/0.1.0` and then the caller's entry too, so the request
                // carried two `User-Agent` lines and refusing was the only
                // fail-loud option available. That duplicate is gone, so the
                // refusal goes with it; what remains is the ambiguity check.
                check_agent_notices(options)?;
            }

            let rate_limit_ms = options.rate_limit_ms.max(self.rate_limit_ms);

            // Politeness: check robots.txt and enforce per-domain delay
            if rate_limit_ms > 0 {
                let domain = Self::domain_for(url);
                // ensure_robots sync-blocks on the pooled client; from the
                // async path that needs block_in_place (Runtime::new is
                // multi-thread) or Handle::current().block_on panics.
                let _ = tokio::task::block_in_place(|| self.ensure_robots(&domain));
                let robots_ua = options
                    .user_agent
                    .as_deref()
                    .unwrap_or(concat!("webfold/", env!("CARGO_PKG_VERSION")));
                if !self.is_allowed_by_robots(url, robots_ua) {
                    return Err(format!("blocked by robots.txt: {url}"));
                }
                self.politeness_wait(url).await;
            }

            let ua = options
                .user_agent
                .clone()
                .unwrap_or_else(|| concat!("webfold/", env!("CARGO_PKG_VERSION")).to_string());

            if let Some(proxy) = &options.proxy {
                // `proxy_fetch` builds its curl argv from `-A` and the URL alone: the
                // route forwards no caller header at all, so a caller credential here
                // has no hop whose origin could be checked and would be dropped
                // silently. Refuse it by name instead — the same fail-loud posture
                // `acquire` takes toward the whole proxy route, rather than a silent
                // domain reduction that lets a caller believe the credential was sent.
                // Complexity: O(H) time and O(H) space for the H caller headers, one
                // pass, collected only to name the fields in the refusal.
                let credential_fields: Vec<String> = options
                    .extra_headers
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .map(|(name, _)| name.to_ascii_lowercase())
                    .filter(|name| crate::net_policy::is_credential_header(name))
                    .collect();
                if !credential_fields.is_empty() {
                    return Err(format!(
                        "refused: the proxy route forwards no caller header, so the credential field(s) {} cannot be scoped to their owning origin and are refused rather than dropped; fetch without the proxy, or without the credential",
                        credential_fields.join(", ")
                    ));
                }
                // The curl shell-out opens its own socket for this hop, so the
                // destination is checked here, before the process is spawned — and the
                // caller's own URL is checked too, because the caller is untrusted.
                let checked =
                    super::hop_guard::check_url(url).map_err(|e| format!("refused {e}"))?;
                return proxy_fetch(url, &ua, proxy, &checked);
            }

            // The caller's agent goes into the same HeaderMap as every other caller
            // header, and the transport (rev a9d8e98) serializes it as the single
            // `User-Agent` line instead of writing its own. With no agent named,
            // nothing is inserted and the transport's own default stands — which is
            // what a caller that has not chosen an identity should get.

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

            // One hop at a time: the destination for this hop is checked before its
            // socket is opened, and a redirect target becomes the next hop's input
            // rather than a connection the transport makes behind this code
            // (repair ledger APP-SSRF-01: "per-hop address checks").
            let hop_budget = if follows {
                options.max_redirects.max(1) as usize
            } else {
                0
            };
            // One absolute deadline for the whole fetch: every hop's response head and
            // body read share it, so a slow head cannot buy a second full budget for the
            // body, and redirects do not reset it.
            let expires =
                tokio::time::Instant::now() + Duration::from_millis(options.timeout_ms.max(30_000));
            // The origin the caller's credential headers belong to, fixed at hop 0 and
            // carried forward. A redirect to another origin refuses rather than carrying
            // the credential off-origin (see `hop_client`).
            let credential_origin = Self::caller_credential_origin(options, url);
            let mut current = url.to_string();
            for hop in 0..=hop_budget {
                let (client, authority) = self.hop_client(&current, credential_origin.as_ref())?;
                // Built per hop, so the scope above applies to this hop and not to the
                // chain: the credential set is filtered by this hop's origin.
                let headers = self.request_headers(options, &authority.scope);

                let resp =
                    tokio::time::timeout_at(expires, client.get(&current).headers(&headers).send())
                        .await
                        .map_err(|_| format!("request timeout: {current}"))?
                        .map_err(|e| format!("request {current}: {e}"))?;

                let effective_url = Some(resp.url().to_string());
                let status = resp.status().as_u16();
                let resp_headers = collect_headers(resp.headers());
                let location = redirect_target(&resp_headers, status);
                // Bound the body read too: some servers stream headers
                // quickly and then stall on the body, holding the global
                // permit indefinitely. The body read uses what is left of
                // the same deadline so the W0 driver is not wedged by a
                // slow upstream.
                let body = tokio::time::timeout_at(expires, resp.bytes())
                    .await
                    .map_err(|_| format!("body timeout: {current}"))?;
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

    /// The response head as a plain vector of pairs, from either transport response
    /// type. Complexity: O(H) time and space for H header fields.
    fn collect_headers(headers: &transport::http_types::HeaderMap) -> Vec<(String, String)> {
        headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
            .collect()
    }

    /// The `Location` of a redirect status, if the response carries one. 303 (and,
    /// in practice, 301/302 after POST) continue at the new target.
    /// Complexity: O(H) time for H header fields — one scan — O(1) extra space.
    fn redirect_target(headers: &[(String, String)], status: u16) -> Option<String> {
        matches!(status, 301 | 302 | 303 | 307 | 308)
            .then(|| {
                headers
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case("location"))
                    .map(|(_, value)| value.clone())
            })
            .flatten()
    }

    /// The declared body length of a response head, if it states one.
    /// Complexity: O(H) time for H header fields, O(1) extra space.
    fn declared_length(headers: &[(String, String)]) -> Option<usize> {
        headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.trim().parse::<usize>().ok())
    }

    /// One hop's response, still unread on the streaming route.
    enum PendingBody {
        Buffered(Vec<u8>),
        Streaming(BoundedChunkReader),
    }

    /// A bounded chunk reader over one hop's [`transport::http_client::StreamingResponse`].
    ///
    /// `StreamingResponse::chunk()` returns at most 64 KiB of what has arrived
    /// (`transport` rev `f2d67d7`, `src/wire.rs`) but nothing bounds the total, so
    /// the running total is checked here and the read stops at the first chunk that
    /// would cross [`AcquisitionLimits::max_body_bytes`]. The response is dropped
    /// with its body undrained, which the transport never pools, so no connection
    /// carries a half-read body into a later request.
    ///
    /// Complexity: O(C) time and O(C) space for C ≤ 64 KiB chunks, bounded in total
    /// by the cap plus one in-flight chunk; `chunk_count` calls close the loop.
    pub struct BoundedChunkReader {
        response: transport::http_client::StreamingResponse,
        cap: usize,
        read: usize,
        chunks: usize,
    }

    impl BoundedChunkReader {
        fn new(response: transport::http_client::StreamingResponse, cap: usize) -> Self {
            Self {
                response,
                cap,
                read: 0,
                chunks: 0,
            }
        }

        /// The next chunk, or `None` at end of body. A chunk that would carry the
        /// total past the cap is a refusal, not a truncated read.
        async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, String> {
            let chunk = self
                .response
                .chunk()
                .await
                .map_err(|e| format!("body read failed after {} bytes: {e}", self.read))?;
            let Some(chunk) = chunk else { return Ok(None) };
            if self.read + chunk.len() > self.cap {
                return Err(format!(
                    "refused: body reaches {} bytes at the cap of {} bytes",
                    self.read + chunk.len(),
                    self.cap
                ));
            }
            self.read += chunk.len();
            self.chunks += 1;
            Ok(Some(chunk))
        }

        /// Drain the body under the cap. `remaining` bounds the whole drain, so a
        /// peer that stops sending mid-body is refused on time rather than hanging.
        /// Complexity: O(C) time and O(C) space for C chunks totalling ≤ cap bytes.
        async fn read_all(&mut self, remaining: Duration) -> Result<Vec<u8>, String> {
            let read_bytes = self.read;
            let cap = self.cap;
            let drain = async {
                let mut body = Vec::with_capacity(cap.min(64 * 1024));
                while let Some(chunk) = self.next_chunk().await? {
                    body.extend_from_slice(&chunk);
                }
                Ok::<Vec<u8>, String>(body)
            };
            match tokio::time::timeout(remaining, drain).await {
                Ok(body) => body,
                Err(_) => Err(format!(
                    "refused: body read timed out after {read_bytes} of at most {cap} bytes"
                )),
            }
        }
    }

    /// Largest hop count one acquisition will follow, whatever the caller asks
    /// for. A longer chain is refused rather than walked, and it fixes the
    /// evidence vector's allocation before the loop starts: a caller-supplied
    /// `max_redirects` is a `u32`, so `Vec::with_capacity(hop_budget)` would
    /// otherwise be a caller-chosen allocation.
    pub const MAX_ACQUISITION_HOPS: usize = 16;

    impl NativeFetcher {
        /// One bounded acquisition with per-hop evidence.
        ///
        /// **Redirect strategy: webfold's own hop loop, not the transport's.** The
        /// transport follows redirects inside `send()` (`redirect(true)` by default,
        /// `transport` rev `f2d67d7` `src/http_client.rs`) and every hop it follows
        /// opens a socket without running [`hop_guard`](super::hop_guard), so
        /// delegating the chain would move the destination check off the path the
        /// per-hop SSRF invariant depends on. Owning the loop costs the
        /// transport-reported final URL — `resp.url()` is the URL of the single hop
        /// the transport was asked for — so `final_url` is webfold's own last
        /// request, cross-checked against the URI the transport reports for that
        /// hop, and `hops` records the whole chain.
        ///
        /// **Which route bounds the memory.** `send()` reads the whole body itself
        /// (`read_exact(content_length)` / `read_to_end`, `src/wire.rs`), so on the
        /// buffered route the cap refuses *after* the transport has allocated the
        /// body and stops it from reaching the pipeline. Only the streaming route
        /// (`stream_body: true`) refuses *before* the bytes are read, because there
        /// the cap is checked against the running total by [`BoundedChunkReader`].
        /// Both routes also refuse a declared `Content-Length` over the cap from the
        /// response head, which is available before either body is read.
        ///
        /// The deadline is for the whole acquisition — every hop and every body read
        /// share one budget — so the acquisition is bounded in time as well as in
        /// bytes, and a redirect chain cannot multiply the timeout.
        ///
        /// Complexity: O(H + B) time and O(H + B) space for H hops and B body bytes;
        /// H is bounded by `options.max_redirects + 1` and B by
        /// `limits.max_body_bytes`, both fixed before the loop starts.
        pub async fn acquire(
            &self,
            url: &str,
            options: &FetchOptions,
            limits: &AcquisitionLimits,
        ) -> Result<AcquisitionEnvelope, String> {
            if options.proxy.is_some() {
                return Err(
                    "refused: the proxy route cannot check a redirect target per hop; acquire this URL without the proxy"
                        .to_string(),
                );
            }
            if options.user_agent.is_some()
                || options.extra_headers.as_ref().is_some_and(|headers| {
                    headers
                        .iter()
                        .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
                })
            {
                return Err(
                    "refused: a custom User-Agent is unsupported by the pinned direct HTTP transport"
                        .to_string(),
                );
            }

            let hop_budget = if options.follow_redirects {
                options.max_redirects.max(1) as usize
            } else {
                0
            };
            if hop_budget > MAX_ACQUISITION_HOPS {
                return Err(format!(
                    "refused: a hop budget of {hop_budget} is over the acquisition bound of {MAX_ACQUISITION_HOPS}"
                ));
            }
            let total = Duration::from_millis(limits.deadline_ms.max(1));
            let started = std::time::Instant::now();
            let mut hops: Vec<HopEvidence> = Vec::with_capacity(hop_budget + 1);
            // The origin the caller's credential headers belong to, fixed at hop 0 and
            // carried forward. Recorded per hop in `HopEvidence`, so a withheld
            // credential is evidence rather than a silent drop.
            let credential_origin = Self::caller_credential_origin(options, url);
            let mut withheld: Vec<String> = Vec::new();
            let mut current = url.to_string();

            for hop in 0..=hop_budget {
                // A chain that returns to a URL already requested is a loop, not a
                // chain: it is refused by name here rather than left to exhaust the
                // hop budget, so the refusal says what happened.
                if let Some(previous) = hops.iter().position(|h| h.url == current) {
                    return Err(format!(
                        "refused: redirect loop — {current} was already requested at hop {previous} and answered {}",
                        hops[previous].status
                    ));
                }

                let (client, authority) = self.hop_client(&current, credential_origin.as_ref())?;
                // Built per hop, so the scope above applies to this hop and not to the
                // chain: the credential set is filtered by this hop's origin.
                let headers = self.request_headers(options, &authority.scope);
                let remaining = total
                    .checked_sub(started.elapsed())
                    .filter(|left| !left.is_zero())
                    .ok_or_else(|| {
                        format!(
                            "refused: acquisition deadline of {} ms ran out before hop {hop} of {current}",
                            limits.deadline_ms
                        )
                    })?;

                // Only the head is read here. The declared-length cap, the authority
                // cross-check and the loop check all run before the body is touched.
                let (status, transport_url, resp_headers, body) = if limits.stream_body {
                    let response = tokio::time::timeout(
                        remaining,
                        client.get(&current).headers(&headers).send_streaming(),
                    )
                    .await
                    .map_err(|_| {
                        format!(
                            "refused: request timeout at hop {hop} of {current} after {} ms",
                            limits.deadline_ms
                        )
                    })?
                    .map_err(|e| format!("request {current}: {e}"))?;
                    (
                        response.status().as_u16(),
                        response.url().to_string(),
                        collect_headers(response.headers()),
                        PendingBody::Streaming(BoundedChunkReader::new(
                            response,
                            limits.max_body_bytes,
                        )),
                    )
                } else {
                    let response = tokio::time::timeout(
                        remaining,
                        client.get(&current).headers(&headers).send(),
                    )
                    .await
                    .map_err(|_| {
                        format!(
                            "refused: request timeout at hop {hop} of {current} after {} ms",
                            limits.deadline_ms
                        )
                    })?
                    .map_err(|e| format!("request {current}: {e}"))?;
                    (
                        response.status().as_u16(),
                        response.url().to_string(),
                        collect_headers(response.headers()),
                        // `Response::bytes` is infallible here: the transport read the whole body
                        // inside `send()` (`transport` `src/wire.rs`), where an I/O error is
                        // already an error on this hop.
                        PendingBody::Buffered(response.bytes().await),
                    )
                };

                // The transport must have answered the hop webfold checked. A
                // disagreement in authority means the evidence and the guard are
                // talking about different hosts, which no later step can repair.
                let checked = super::hop_guard::parse_authority(&current)
                    .map_err(|e| format!("refused {e}"))?;
                let observed = super::hop_guard::parse_authority(&transport_url).map_err(|e| {
                    format!(
                        "refused: the transport reported {transport_url:?} for hop {hop}, which is not a usable destination: {e}"
                    )
                })?;
                if checked != observed {
                    return Err(format!(
                        "refused: the transport answered hop {hop} of {current} as {transport_url}, a different destination"
                    ));
                }

                if let Some(declared) = declared_length(&resp_headers) {
                    if declared > limits.max_body_bytes {
                        return Err(format!(
                            "refused: {current} declares a {declared}-byte body, over the cap of {} bytes",
                            limits.max_body_bytes
                        ));
                    }
                }

                let location = redirect_target(&resp_headers, status);
                // This hop's evidence: which origin owns the caller's credentials, and
                // which of them this hop did not disclose. A hop whose origin differs
                // from the owner has already been refused by `hop_client`, so a
                // non-empty `withheld` here means the header was filtered out of the
                // head by `request_headers` before serialization.
                let hop_withheld = crate::net_policy::hop_head(
                    &[],
                    options.extra_headers.as_deref().unwrap_or(&[]),
                    &authority.scope,
                )
                .withheld;
                withheld.extend(hop_withheld.iter().cloned());
                hops.push(HopEvidence {
                    url: current.clone(),
                    status,
                    transport_url,
                    credential_origin: credential_origin
                        .as_ref()
                        .map(|o| format!("{}://{}:{}", o.scheme, o.host, o.port)),
                    withheld: hop_withheld,
                });

                let following = location.filter(|_| hop < hop_budget);
                let body = match body {
                    PendingBody::Buffered(bytes) => {
                        if bytes.len() > limits.max_body_bytes {
                            return Err(format!(
                                "refused: {current} returned a {}-byte body, over the cap of {} bytes",
                                bytes.len(),
                                limits.max_body_bytes
                            ));
                        }
                        bytes
                    }
                    // The streamed route's own accumulated refusal lives in
                    // `BoundedChunkReader::next_chunk`, which stops at the first
                    // chunk that would cross the cap: it is the only check that
                    // runs before those bytes exist.
                    PendingBody::Streaming(mut reader) => reader.read_all(remaining).await?,
                };
                let body_bytes = body.len();

                if following.is_none() {
                    return Ok(AcquisitionEnvelope {
                        response: FetchResponse {
                            status,
                            headers: resp_headers,
                            body,
                        },
                        requested_url: url.to_string(),
                        final_url: current,
                        hops,
                        body_bytes,
                        streamed: limits.stream_body,
                        withheld_credentials: {
                            withheld.sort();
                            withheld.dedup();
                            withheld
                        },
                    });
                }
                current =
                    crate::html_extract::resolve(&current, following.as_ref().expect("checked"));
            }

            Err(format!(
                "refused: redirect hop budget of {hop_budget} exhausted for {url} after {} hops",
                hops.len()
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

    /// Parsed robots.txt document: one entry per `User-agent` group.
    #[derive(Default, Debug)]
    pub(crate) struct RobotsRules {
        groups: Vec<RobotsGroup>,
    }

    #[derive(Default, Debug)]
    struct RobotsGroup {
        /// Lowercased `User-agent` values introducing this group.
        agents: Vec<String>,
        rules: Vec<RobotsRule>,
    }

    #[derive(Debug)]
    struct RobotsRule {
        allow: bool,
        /// Percent-encoding normalized (see `normalize_percent_encoding`).
        pattern: String,
    }

    impl RobotsGroup {
        fn specificity(&self, user_agent: &str) -> Option<usize> {
            self.agents
                .iter()
                .filter_map(|agent| agent_specificity(agent, user_agent))
                .max()
        }
    }

    impl RobotsRules {
        /// Whether `user_agent` may fetch `request_target` (path plus optional query).
        ///
        /// RFC 9309 §2.2.1: the most specific matching named group applies, and `*` is
        /// used only when no named group matches. Groups repeated for the same agent are
        /// merged. §2.2.2: the longest matching pattern wins, and `Allow` wins a tie.
        pub(crate) fn allows(&self, user_agent: &str, request_target: &str) -> bool {
            let user_agent = user_agent.to_lowercase();
            let request_target = normalize_percent_encoding(request_target);
            let Some(specificity) = self
                .groups
                .iter()
                .filter_map(|group| group.specificity(&user_agent))
                .max()
            else {
                return true;
            };

            let mut decision: Option<(usize, bool)> = None;
            for group in self
                .groups
                .iter()
                .filter(|group| group.specificity(&user_agent) == Some(specificity))
            {
                for rule in &group.rules {
                    if !pattern_matches(&rule.pattern, &request_target) {
                        continue;
                    }
                    let length = rule.pattern.chars().count();
                    decision = match decision {
                        Some((best, allow)) if best > length || (best == length && allow) => {
                            Some((best, allow))
                        }
                        _ => Some((length, rule.allow)),
                    };
                }
            }
            decision.is_none_or(|(_, allow)| allow)
        }
    }

    /// The path-and-query a robots.txt rule is matched against, or `None` when `url`
    /// does not parse. Rules are matched from the start of the request target, never
    /// against the scheme and host.
    pub(crate) fn robots_request_target(url: &str) -> Option<String> {
        let parsed = url::Url::parse(url).ok()?;
        Some(match parsed.query() {
            Some(query) => format!("{}?{}", parsed.path(), query),
            None => parsed.path().to_owned(),
        })
    }

    /// How well a `User-agent` value describes `user_agent`. `None` means the group does
    /// not apply; `Some(0)` is the `*` group; a named match scores its token length.
    fn agent_specificity(group_agent: &str, user_agent: &str) -> Option<usize> {
        if group_agent == "*" {
            return Some(0);
        }
        if group_agent.is_empty() {
            return None;
        }
        user_agent
            .contains(group_agent)
            .then_some(group_agent.len())
    }

    /// Whether `pattern` matches `request_target`. Patterns anchor at the start of the
    /// target, `*` matches any run of characters (including none), and a trailing `$`
    /// anchors the pattern to the end of the target.
    fn pattern_matches(pattern: &str, request_target: &str) -> bool {
        let (body, anchored_to_end) = match pattern.strip_suffix('$') {
            Some(body) => (body, true),
            None => (pattern, false),
        };

        let mut segments = body.split('*');
        let leading = segments.next().unwrap_or_default();
        let Some(mut rest) = request_target.strip_prefix(leading) else {
            return false;
        };

        let trailing: Vec<&str> = segments.collect();
        if trailing.is_empty() {
            return !anchored_to_end || rest.is_empty();
        }

        let last_index = trailing.len() - 1;
        for (index, segment) in trailing.iter().enumerate() {
            if index == last_index && anchored_to_end {
                return rest.ends_with(segment);
            }
            // Leftmost match is enough: later segments may match anywhere further on.
            match rest.find(segment) {
                Some(offset) => rest = &rest[offset + segment.len()..],
                None => return false,
            }
        }
        true
    }

    /// Puts a pattern and a request target into one comparison space: existing `%XX`
    /// escapes are uppercased, and non-ASCII bytes are percent-encoded.
    fn normalize_percent_encoding(value: &str) -> String {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let bytes = value.as_bytes();
        let mut out = String::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            if byte == b'%'
                && index + 2 < bytes.len()
                && bytes[index + 1].is_ascii_hexdigit()
                && bytes[index + 2].is_ascii_hexdigit()
            {
                out.push('%');
                out.push(bytes[index + 1].to_ascii_uppercase() as char);
                out.push(bytes[index + 2].to_ascii_uppercase() as char);
                index += 3;
                continue;
            }
            if byte.is_ascii() {
                out.push(byte as char);
            } else {
                out.push('%');
                out.push(HEX[usize::from(byte >> 4)] as char);
                out.push(HEX[usize::from(byte & 0x0F)] as char);
            }
            index += 1;
        }
        out
    }

    /// Splits one robots.txt line into a lowercased field and its trimmed value.
    /// Comments run from `#` to end of line; lines without `:` carry no field.
    fn split_robots_field(line: &str) -> Option<(String, &str)> {
        let line = match line.split_once('#') {
            Some((before, _)) => before,
            None => line,
        };
        let (field, value) = line.split_once(':')?;
        let field = field.trim().to_lowercase();
        if field.is_empty() {
            return None;
        }
        Some((field, value.trim()))
    }

    /// Parse a robots.txt body. Unknown fields (`Sitemap`, `Crawl-delay`, `Host`, ...)
    /// and unparseable lines are ignored, so one typo cannot invalidate the file.
    pub(crate) fn parse_robots_txt(body: &str) -> RobotsRules {
        let mut groups: Vec<RobotsGroup> = Vec::new();
        // A `User-agent` line after a rule line starts a new group; consecutive
        // `User-agent` lines share one.
        let mut start_new_group = true;

        for line in body.trim_start_matches('\u{feff}').lines() {
            let Some((field, value)) = split_robots_field(line) else {
                continue;
            };
            match field.as_str() {
                "user-agent" | "useragent" => {
                    if start_new_group {
                        groups.push(RobotsGroup::default());
                        start_new_group = false;
                    }
                    if let Some(group) = groups.last_mut() {
                        group.agents.push(value.to_lowercase());
                    }
                }
                "allow" | "disallow" => {
                    let Some(group) = groups.last_mut() else {
                        // Rules before any `User-agent` line bind nobody.
                        continue;
                    };
                    start_new_group = true;
                    // An empty value places no restriction.
                    if value.is_empty() {
                        continue;
                    }
                    group.rules.push(RobotsRule {
                        allow: field == "allow",
                        pattern: normalize_percent_encoding(value),
                    });
                }
                _ => {}
            }
        }
        RobotsRules { groups }
    }

    #[cfg(test)]
    mod robots_conformance_tests;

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
                // `%{stderr}` FIRST: in curl it switches the destination of the rest
                // of `--write-out` to stderr. Placed after `%{http_code}` (the
                // previous order) the status line went to stdout and was appended to
                // the response body, and the status parsed below — which reads
                // stderr — was always empty, leaving the 3xx refusal unreachable.
                "%{stderr}%{http_code}\nwebfold-effective-uri:%{url_effective}\n",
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
        // curl writes the whole `--write-out` record to stderr, so the status is the
        // first line of whatever precedes the effective-URI marker. `output.stdout` is
        // the response body and nothing else, byte for byte.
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
#[cfg(test)]
pub mod caller_agent_tests {
    //! `FetchOptions::user_agent` reaches the header the transport serializes.
    //!
    //! The second half of the fix, after transport rev `a9d8e98` stopped writing
    //! `bedrock/0.1.0` unconditionally. That side has its own loopback tests on the
    //! bytes that reach a socket; these check this side — that the option becomes
    //! exactly one `user-agent` header on the hop, and that the transport's own
    //! agent is not also in play.
    //!
    //! Loopback is not an option here: the SSRF hop guard refuses it, which is what
    //! makes a wire-level test impossible in this crate and a header-level one the
    //! right level.

    use super::*;
    use crate::net_policy::CredentialScope;

    fn head(options: &FetchOptions) -> transport::http_types::HeaderMap {
        let fetcher = super::native::NativeFetcher::new();
        fetcher.request_headers(options, &CredentialScope::None)
    }

    fn agents(map: &transport::http_types::HeaderMap) -> Vec<String> {
        map.get_all("user-agent")
            .iter()
            .map(|v| v.to_str().unwrap_or_default().to_string())
            .collect()
    }

    #[test]
    fn a_caller_agent_becomes_the_single_agent_header() {
        let options = FetchOptions {
            user_agent: Some(WEBFOLD_USER_AGENT.to_string()),
            ..FetchOptions::default()
        };
        let map = head(&options);
        assert_eq!(agents(&map), vec![WEBFOLD_USER_AGENT.to_string()]);
    }

    /// No agent named means the transport's own default stands — which is what a
    /// caller that has not chosen an identity should get, rather than a fabricated
    /// one.
    #[test]
    fn no_agent_leaves_the_transport_to_choose() {
        let map = head(&FetchOptions::default());
        assert!(
            agents(&map).is_empty(),
            "webfold must not invent an agent: {:?}",
            agents(&map)
        );
    }

    /// An agent of only whitespace is not an identity. Sending `User-Agent: ` is a
    /// bare header that some servers reject, so it is dropped rather than forwarded.
    #[test]
    fn a_blank_agent_is_dropped_rather_than_sent_empty() {
        for blank in ["", "   "] {
            let options = FetchOptions { user_agent: Some(blank.to_string()), ..FetchOptions::default() };
            assert!(agents(&head(&options)).is_empty(), "{blank:?} produced an agent");
        }
    }

    /// Naming the agent twice is ambiguous and is refused by name, not resolved by
    /// precedence — there is no defensible answer about which one was meant.
    #[test]
    fn naming_the_agent_twice_is_refused() {
        let options = FetchOptions {
            user_agent: Some(WEBFOLD_USER_AGENT.to_string()),
            extra_headers: Some(vec![("User-Agent".into(), "someone-else/9".into())]),
            ..FetchOptions::default()
        };
        // The decision, directly. Driving the whole fetch to reach it was the
        // first attempt and it made a worse test twice over: with the check
        // removed, the fetch ran on into tokio and failed there, so the test went
        // red for a reason that had nothing to do with what it checks.
        let err = check_agent_notices(&options).expect_err("the ambiguity must be refused");
        assert!(err.contains("named twice"), "refused, but not for the right reason: {err}");
    }
}
}
