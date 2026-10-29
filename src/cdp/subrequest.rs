//! Requests a page's own script makes (`fetch`, `XMLHttpRequest`).
//!
//! The interpreter that runs page script is synchronous, so these run to completion on a helper thread (with its own
//! runtime) while the caller waits. The browser context's cookies are lent to it for the duration of one CDP call and
//! taken back afterwards (`NetCtx`).

use super::cookies::{parse_set_cookie, CookieJar};
use std::time::Duration;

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
    format!("{}://{}", scheme.to_ascii_lowercase(), rest[..end].to_ascii_lowercase())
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
                post: req.body.as_ref().map(|b| String::from_utf8_lossy(b).into_owned()),
            });
            return Err(e.into());
        }
        let jar = self.jar.clone();
        let ua = self.user_agent.clone();
        let extra = self.extra_headers.clone();
        let lang = self.accept_language.clone();
        let outcome = std::thread::scope(|s| {
            s.spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| format!("runtime: {e}"))?;
                rt.block_on(run(jar, &ua, &extra, lang.as_deref(), req))
            })
            .join()
            .unwrap_or_else(|_| Err("request thread panicked".into()))
        });
        match outcome {
            Ok((fetched, jar, request_headers)) => {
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
                    post: req.body.as_ref().map(|b| String::from_utf8_lossy(b).into_owned()),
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
                    post: req.body.as_ref().map(|b| String::from_utf8_lossy(b).into_owned()),
                });
                Err(e)
            }
        }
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
    let mut sent: Vec<(String, String)> = Vec::new();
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
            put(&mut hm, "Referer", req.referrer.split('#').next().unwrap_or(""));
        }
        let cross = origin_of(&url) != page_origin;
        if cross || !matches!(method.as_str(), "GET" | "HEAD") {
            put(&mut hm, "Origin", &page_origin);
        }
        for (k, v) in extra.iter().chain(req.headers.iter()) {
            let lower = k.to_ascii_lowercase();
            if matches!(lower.as_str(), "host" | "content-length" | "cookie" | "user-agent") {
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
        let client = transport::http_client::Client::builder().redirect(false).build();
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
        if req.credentials != Credentials::Omit && (!cross || req.credentials == Credentials::Include) {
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
        let bytes = resp.bytes().await;
        return Ok((
            Fetched { url, status, headers, body: bytes.to_vec(), redirected },
            jar,
            sent,
        ));
    }
    Err("net::ERR_TOO_MANY_REDIRECTS".into())
}
