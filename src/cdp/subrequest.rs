//! Requests a page's own script makes (`fetch`, `XMLHttpRequest`).
//!
//! The interpreter that runs page script is synchronous, so these run to completion on a helper thread (with its own
//! runtime) while the caller waits. The browser context's cookies are lent to it for the duration of one CDP call and
//! taken back afterwards (`NetCtx`).

use super::cookies::{parse_set_cookie, CookieJar};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Largest response body the cache keeps; a bigger one is fetched every time.
const CACHE_MAX_BODY: usize = 8 << 20;

/// Responses to page requests kept for reuse, one per browser context. Only a 200 GET with no `Set-Cookie` or `Vary`
/// header, whose `Cache-Control` makes it fresh (`max-age` > 0, or `immutable`), is kept; a request that carries
/// cookies is never answered from it, and `Network.setCacheDisabled` bypasses it.
#[derive(Default)]
pub(crate) struct SubresourceCache {
    entries: HashMap<String, (Fetched, Instant)>,
}

impl SubresourceCache {
    fn fresh(&mut self, url: &str) -> Option<Fetched> {
        let now = Instant::now();
        match self.entries.get(url) {
            Some((f, until)) if now < *until => Some(f.clone()),
            Some(_) => {
                self.entries.remove(url);
                None
            }
            None => None,
        }
    }
}

/// How long a response may be reused without the network, from its headers; `None` when it must not be kept.
fn fresh_lifetime(status: u16, headers: &[(String, String)]) -> Option<Duration> {
    if status != 200 {
        return None;
    }
    let mut max_age: Option<u64> = None;
    let mut immutable = false;
    for (name, value) in headers {
        match name.to_ascii_lowercase().as_str() {
            "set-cookie" | "vary" => return None,
            "pragma" if value.trim().eq_ignore_ascii_case("no-cache") => return None,
            "cache-control" => {
                for directive in value.split(',') {
                    let d = directive.trim().to_ascii_lowercase();
                    if d == "no-store" || d == "no-cache" {
                        return None;
                    } else if let Some(n) = d.strip_prefix("max-age=") {
                        max_age = n.trim_matches('"').parse().ok();
                    } else if d == "immutable" {
                        immutable = true;
                    }
                }
            }
            _ => {}
        }
    }
    match (max_age, immutable) {
        (Some(s), _) if s > 0 => Some(Duration::from_secs(s)),
        (None, true) => Some(Duration::from_secs(31_536_000)),
        _ => None,
    }
}

/// What a sub-request needs from the connection, copied in when a CDP call starts.
#[derive(Default)]
pub(crate) struct NetCtx {
    pub(super) jar: CookieJar,
    pub(super) user_agent: String,
    pub(super) extra_headers: Vec<(String, String)>,
    pub(super) accept_language: Option<String>,
    pub(super) offline: bool,
    pub(super) blocked: Vec<String>,
    /// Requests made since the connection last looked, for `Network.*` events.
    pub(super) log: Vec<Logged>,
    pub(super) cookies_changed: bool,
    /// `Fetch.enable` patterns of the page: `(url glob, resource type)`; `None` when the client has not enabled `Fetch`.
    pub(super) intercept: Option<Vec<(String, Option<String>, bool)>>,
    /// `Fetch.enable` `handleAuthRequests`.
    pub(crate) handle_auth: bool,
    /// The browser context's response cache; `None` when the context has none.
    pub(crate) cache: Option<Arc<Mutex<SubresourceCache>>>,
    /// `Network.setCacheDisabled` of the page: no reads from, and no writes to, the cache.
    pub(crate) cache_disabled: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Logged {
    pub url: String,
    pub method: String,
    pub request_headers: Vec<(String, String)>,
    pub status: u16,
    pub response_headers: Vec<(String, String)>,
    pub size: usize,
    pub failed: Option<String>,
    pub resource_type: &'static str,
    pub body: Vec<u8>,
    /// What the request sent as its body.
    pub post: Option<String>,
    /// Answered from the cache, without a request on the network.
    pub from_cache: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Credentials {
    Omit,
    SameOrigin,
    Include,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RedirectMode {
    Follow,
    Manual,
    Error,
}

#[derive(Clone)]
pub(crate) struct SubReq {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub credentials: Credentials,
    pub redirect: RedirectMode,
    /// The page making the request.
    pub referrer: String,
    pub resource_type: &'static str,
}

#[derive(Clone)]
pub(crate) struct Fetched {
    pub url: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub redirected: bool,
}

fn origin_of(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    format!(
        "{}://{}",
        scheme.to_ascii_lowercase(),
        rest[..end].to_ascii_lowercase()
    )
}

fn glob(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut rest = text;
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() {
            continue;
        }
        match rest.find(p) {
            Some(at) if i > 0 || at == 0 => rest = &rest[at + p.len()..],
            _ => return false,
        }
    }
    parts.last().is_some_and(|l| l.is_empty()) || rest.is_empty()
}

impl NetCtx {
    /// The `Cookie` header a request to `url` carries.
    pub(crate) fn cookie_header(&self, url: &str) -> Option<String> {
        self.jar.header_for(url)
    }

    /// The client's `Fetch.enable` patterns ask to see this request before it goes out.
    pub(crate) fn intercepts(&self, req: &SubReq) -> bool {
        self.matches_stage(req, false)
    }

    /// The patterns ask to see this request's response before the page does.
    pub(crate) fn intercepts_response(&self, req: &SubReq) -> bool {
        self.matches_stage(req, true)
    }

    fn matches_stage(&self, req: &SubReq, response: bool) -> bool {
        match &self.intercept {
            None => false,
            // no patterns at all: every request, at the request stage
            Some(pats) if pats.is_empty() => !response,
            Some(pats) => pats.iter().any(|(g, t, resp)| {
                *resp == response
                    && super::network::glob_matches(if g.is_empty() { "*" } else { g }, &req.url)
                    && t.as_deref().map_or(true, |t| t == req.resource_type)
            }),
        }
    }

    /// Perform `req`, following redirects as its mode says.
    pub(crate) fn fetch(&mut self, req: &SubReq) -> Result<Fetched, String> {
        self.fetch_inner(req, None)
    }

    /// [`fetch`](Self::fetch) bounded by `deadline`: the request, its redirects and its body are
    /// abandoned at the deadline and the call answers a timeout error instead of hanging.
    pub(crate) fn fetch_until(
        &mut self,
        req: &SubReq,
        deadline: std::time::Instant,
    ) -> Result<Fetched, String> {
        self.fetch_inner(req, Some(deadline))
    }

    fn fetch_inner(
        &mut self,
        req: &SubReq,
        deadline: Option<std::time::Instant>,
    ) -> Result<Fetched, String> {
        let early = if self.offline {
            Some("net::ERR_INTERNET_DISCONNECTED")
        } else if self.blocked.iter().any(|p| glob(p, &req.url)) {
            Some("net::ERR_BLOCKED_BY_CLIENT")
        } else {
            None
        };
        if let Some(e) = early {
            self.log.push(Logged {
                url: req.url.clone(),
                method: req.method.clone(),
                request_headers: req.headers.clone(),
                status: 0,
                response_headers: Vec::new(),
                size: 0,
                failed: Some(e.to_string()),
                resource_type: req.resource_type,
                body: Vec::new(),
                post: req
                    .body
                    .as_ref()
                    .map(|b| String::from_utf8_lossy(b).into_owned()),
                from_cache: false,
            });
            return Err(e.into());
        }
        // A cached response stands for the request when it is a GET with no body, the context has a cache, the page has
        // not disabled it, and no cookie would have been sent with it (a credentialed answer is not shared).
        let sends_cookie = match req.credentials {
            Credentials::Omit => false,
            Credentials::SameOrigin => origin_of(&req.url) == origin_of(&req.referrer),
            Credentials::Include => true,
        } && self.jar.header_for(&req.url).is_some();
        let cache = self.cache.clone().filter(|_| {
            !self.cache_disabled
                && !sends_cookie
                && req.method.eq_ignore_ascii_case("GET")
                && req.body.is_none()
        });
        if let Some(hit) = cache.as_ref().and_then(|c| c.lock().ok()?.fresh(&req.url)) {
            self.log.push(Logged {
                url: hit.url.clone(),
                method: req.method.clone(),
                request_headers: req.headers.clone(),
                status: hit.status,
                response_headers: hit.headers.clone(),
                size: hit.body.len(),
                failed: None,
                resource_type: req.resource_type,
                body: hit.body.iter().take(8 << 20).copied().collect(),
                post: None,
                from_cache: true,
            });
            return Ok(hit);
        }
        let jar = self.jar.clone();
        let ua = self.user_agent.clone();
        let extra = self.extra_headers.clone();
        let lang = self.accept_language.clone();
        let outcome = std::thread::scope(|s| {
            s.spawn(|| {
                crate::headless::net_runtime().block_on(async {
                    match deadline {
                        None => run(jar, &ua, &extra, lang.as_deref(), req).await,
                        Some(at) => {
                            let left = at.saturating_duration_since(std::time::Instant::now());
                            match tokio::time::timeout(
                                left,
                                run(jar, &ua, &extra, lang.as_deref(), req),
                            )
                            .await
                            {
                                Ok(outcome) => outcome,
                                Err(_) => Err("net::ERR_TIMED_OUT".to_string()),
                            }
                        }
                    }
                })
            })
            .join()
            .unwrap_or_else(|_| Err("request thread panicked".into()))
        });
        match outcome {
            Ok((fetched, jar, request_headers)) => {
                if let (Some(cache), Some(lifetime)) =
                    (&cache, fresh_lifetime(fetched.status, &fetched.headers))
                {
                    if !fetched.redirected && fetched.body.len() <= CACHE_MAX_BODY {
                        if let Ok(mut c) = cache.lock() {
                            c.entries.insert(
                                req.url.clone(),
                                (fetched.clone(), Instant::now() + lifetime),
                            );
                        }
                    }
                }
                if jar != self.jar {
                    self.cookies_changed = true;
                    self.jar = jar;
                }
                self.log.push(Logged {
                    url: fetched.url.clone(),
                    method: req.method.clone(),
                    request_headers,
                    status: fetched.status,
                    response_headers: fetched.headers.clone(),
                    size: fetched.body.len(),
                    failed: None,
                    resource_type: req.resource_type,
                    body: fetched.body.iter().take(8 << 20).copied().collect(),
                    post: req
                        .body
                        .as_ref()
                        .map(|b| String::from_utf8_lossy(b).into_owned()),
                    from_cache: false,
                });
                Ok(fetched)
            }
            Err(e) => {
                self.log.push(Logged {
                    url: req.url.clone(),
                    method: req.method.clone(),
                    request_headers: req.headers.clone(),
                    status: 0,
                    response_headers: Vec::new(),
                    size: 0,
                    failed: Some(e.clone()),
                    resource_type: req.resource_type,
                    body: Vec::new(),
                    post: req
                        .body
                        .as_ref()
                        .map(|b| String::from_utf8_lossy(b).into_owned()),
                    from_cache: false,
                });
                Err(e)
            }
        }
    }
}

/// One sub-request a page script made on an engine that has no network context, handed to the embedder that performs it.
pub(crate) struct PageNetCall {
    pub(crate) req: SubReq,
    /// Where the embedder's answer goes. Dropping it unanswered reads as a disconnected network.
    pub(crate) reply: std::sync::mpsc::Sender<Result<Fetched, String>>,
}

/// The channel to the embedder that performs an engine's page sub-requests (`Engine::set_page_net`). It holds no borrow,
/// so an engine that owns it stays `'static`; the embedder keeps the receiving end and answers each call.
#[derive(Clone)]
pub(crate) struct PageNet {
    calls: std::sync::mpsc::Sender<PageNetCall>,
    /// Nanoseconds the engine has spent waiting for answers, shared with its owner (who takes it out of the script budget).
    waited_ns: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl PageNet {
    pub(crate) fn new(
        calls: std::sync::mpsc::Sender<PageNetCall>,
        waited_ns: std::sync::Arc<std::sync::atomic::AtomicU64>,
    ) -> Self {
        Self { calls, waited_ns }
    }

    /// Ask the embedder for `req` and wait for its answer. An embedder that is gone answers as a disconnected network.
    pub(crate) fn call(&self, req: &SubReq) -> Result<Fetched, String> {
        self.call_inner(req, None)
    }

    /// [`call`](Self::call) bounded by `deadline`: an embedder that has not answered by then
    /// reads as a timed-out network.
    pub(crate) fn call_until(
        &self,
        req: &SubReq,
        deadline: std::time::Instant,
    ) -> Result<Fetched, String> {
        self.call_inner(req, Some(deadline))
    }

    fn call_inner(
        &self,
        req: &SubReq,
        deadline: Option<std::time::Instant>,
    ) -> Result<Fetched, String> {
        let (reply, answer) = std::sync::mpsc::channel();
        let call = PageNetCall {
            req: req.clone(),
            reply,
        };
        if self.calls.send(call).is_err() {
            return Err("net::ERR_INTERNET_DISCONNECTED".to_string());
        }
        let started = Instant::now();
        let answered = match deadline {
            Some(at) => {
                let left = at.saturating_duration_since(Instant::now());
                match answer.recv_timeout(left) {
                    Ok(a) => a,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        Err("net::ERR_TIMED_OUT".to_string())
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                        Err("net::ERR_INTERNET_DISCONNECTED".to_string())
                    }
                }
            }
            None => answer
                .recv()
                .unwrap_or_else(|_| Err("net::ERR_INTERNET_DISCONNECTED".to_string())),
        };
        let waited = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.waited_ns
            .fetch_add(waited, std::sync::atomic::Ordering::Relaxed);
        answered
    }
}

type Done = (Fetched, CookieJar, Vec<(String, String)>);

async fn run(
    mut jar: CookieJar,
    ua: &str,
    extra: &[(String, String)],
    lang: Option<&str>,
    req: &SubReq,
) -> Result<Done, String> {
    use transport::http_types::{HeaderMap, Method};
    let page_origin = origin_of(&req.referrer);
    let mut url = req.url.clone();
    let mut method = req.method.to_ascii_uppercase();
    let mut body = req.body.clone();
    let mut redirected = false;
    let mut sent: Vec<(String, String)>;
    for _ in 0..21 {
        let mut hm = HeaderMap::new();
        let mut shown: Vec<(String, String)> = Vec::new();
        let mut put = |hm: &mut HeaderMap, k: &str, v: &str| {
            hm.insert(k, v);
            shown.retain(|(x, _)| !x.eq_ignore_ascii_case(k));
            shown.push((k.to_string(), v.to_string()));
        };
        put(&mut hm, "Accept", "*/*");
        put(&mut hm, "Accept-Encoding", "identity");
        put(&mut hm, "Accept-Language", lang.unwrap_or("en-US,en;q=0.9"));
        if !req.referrer.is_empty() {
            put(
                &mut hm,
                "Referer",
                req.referrer.split('#').next().unwrap_or(""),
            );
        }
        // a kept-alive connection left over from the document fetch is not reused by the transport reliably: the
        // response never arrives on it (an HTTP/1.1 server that keeps connections open stalls every same-origin request)
        put(&mut hm, "Connection", "close");
        let cross = origin_of(&url) != page_origin;
        if cross || !matches!(method.as_str(), "GET" | "HEAD") {
            put(&mut hm, "Origin", &page_origin);
        }
        for (k, v) in extra.iter().chain(req.headers.iter()) {
            let lower = k.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "host" | "content-length" | "cookie" | "user-agent"
            ) {
                continue;
            }
            put(&mut hm, k, v);
        }
        let send_cookies = match req.credentials {
            Credentials::Omit => false,
            Credentials::SameOrigin => !cross,
            Credentials::Include => true,
        };
        if send_cookies {
            if let Some(c) = jar.header_for(&url) {
                put(&mut hm, "Cookie", &c);
            }
        }
        let _ = ua; // the transport writes its own User-Agent
        let client = transport::http_client::Client::builder()
            .redirect(false)
            .build();
        let m: Method = method.parse().map_err(|_| format!("bad method {method}"))?;
        let mut builder = client.request(m, &url).headers(&hm);
        if let Some(b) = &body {
            if !matches!(method.as_str(), "GET" | "HEAD") {
                builder = builder.body(b.clone());
            }
        }
        let resp = tokio::time::timeout(Duration::from_secs(30), builder.send())
            .await
            .map_err(|_| format!("net::ERR_TIMED_OUT {url}"))?
            .map_err(|e| format!("net::ERR_FAILED {e}"))?;
        sent = shown;
        let status = resp.status().as_u16();
        let headers: Vec<(String, String)> = resp
            .headers()
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
            .collect();
        if req.credentials != Credentials::Omit
            && (!cross || req.credentials == Credentials::Include)
        {
            for (k, v) in &headers {
                if k.eq_ignore_ascii_case("set-cookie") {
                    if let Some(c) = parse_set_cookie(v, &url) {
                        jar.set(c);
                    }
                }
            }
        }
        let location = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("location"))
            .map(|(_, v)| v.clone());
        if (300..400).contains(&status) && req.redirect != RedirectMode::Manual {
            if let Some(loc) = location {
                if req.redirect == RedirectMode::Error {
                    return Err("net::ERR_FAILED redirect not allowed".into());
                }
                url = crate::cdp::input::resolve_url(&url, &loc);
                redirected = true;
                if status == 303 || (matches!(status, 301 | 302) && method == "POST") {
                    method = "GET".into();
                    body = None;
                }
                continue;
            }
        }
        // Refuse an announced oversized style sheet body. `RequestBuilder::send` has already
        // buffered the whole response by the time this runs, so this is a post-transfer refusal,
        // not a pre-buffer bound: the retained body is bounded by the cap in
        // `Engine::fetch_stylesheet`. `RequestBuilder::send_streaming` is the follow-up that
        // would make it a real pre-buffer bound.
        if req.resource_type == "Stylesheet" {
            let announced = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, v)| v.trim().parse::<usize>().ok());
            if announced.is_some_and(|n| n > crate::engine::MAX_STYLESHEET_BYTES) {
                return Err("net::ERR_FAILED style sheet body over the size cap".into());
            }
        }
        let bytes = resp.bytes().await;
        return Ok((
            Fetched {
                url,
                status,
                headers,
                body: bytes.to_vec(),
                redirected,
            },
            jar,
            sent,
        ));
    }
    Err("net::ERR_TOO_MANY_REDIRECTS".into())
}
