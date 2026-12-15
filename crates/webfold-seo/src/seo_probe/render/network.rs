//! What a page script's own requests may do on the render path.
//!
//! The render engine has no network context of its own, so a request the scripts make (`fetch`, XMLHttpRequest, a
//! script or image they insert, a sub-resource of a dynamic element) reaches this module through `Engine::net_fetch`,
//! as a `PageNetCall`, and is answered here on the audit's thread. The rules, all enforced here:
//!
//! - GET and HEAD go through `ProbeCx::backend`, which applies the destination guard on every hop. HEAD is sent as GET
//!   and its body is dropped, because the backend trait has no method.
//! - POST is sent only when `AuditOptions::script_post` is set and `live_network` is true. It is a direct request, the
//!   one socket this path opens: its URL passes `hop_guard::check_url` first and redirects are not followed.
//! - Any other method is not sent. The page gets a network error and the attempt is recorded with `blocked: "method"`.
//! - Credentials are never added: no cookie, no `Authorization`. The page's own credential headers are dropped.
//! - Bounds per page: `MAX_SCRIPT_REQUESTS` requests, `MAX_RESPONSE_BYTES` per response, `SCRIPT_REQUEST_TIME` of
//!   network time. Past a bound a request fails and the page's `script_request_budget_exhausted` is set.
//! - A service worker registration is not connected: it fails and is recorded as unsupported.

use super::facts::ScriptRequestFact;
use crate::cdp::{Fetched, SubReq};
use crate::fetch::{hop_guard, FetchOptions};
use crate::seo_probe::ProbeCx;
use std::time::{Duration, Instant};

/// Requests a page's scripts may cause, counting blocked ones too.
pub(super) const MAX_SCRIPT_REQUESTS: usize = 50;
/// Largest response body handed to the page.
pub(super) const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
/// Network time the page's requests may spend in total.
pub(super) const SCRIPT_REQUEST_TIME: Duration = Duration::from_secs(10);

/// What the render has served for one page.
#[derive(Debug, Default)]
pub(super) struct Served {
    /// Requests seen, sent or not.
    pub requests: usize,
    /// Time spent in the backend or the socket answering them.
    pub spent: Duration,
    /// True once a request was refused for the budget.
    pub exhausted: bool,
    /// One entry per request that was attempted (sent, or blocked by method).
    pub facts: Vec<ScriptRequestFact>,
    /// Features the render does not connect, one line each.
    pub unsupported: Vec<String>,
}

/// Answer one request a page script made. `Err` is the network error the page sees.
pub(super) fn serve(
    cx: &ProbeCx<'_>,
    req: &SubReq,
    served: &mut Served,
) -> Result<Fetched, String> {
    if served.requests >= MAX_SCRIPT_REQUESTS || served.spent >= SCRIPT_REQUEST_TIME {
        served.exhausted = true;
        return Err("net::ERR_INSUFFICIENT_RESOURCES".to_string());
    }
    served.requests += 1;
    if req.resource_type == "ServiceWorker" {
        served.unsupported.push(format!(
            "service worker registration is not connected: {}",
            req.url
        ));
        return Err("net::ERR_FAILED service workers are not connected".to_string());
    }
    let method = req.method.to_ascii_uppercase();
    let blocked = match method.as_str() {
        "GET" | "HEAD" => None,
        "POST" if cx.options.script_post => None,
        _ => Some("method"),
    };
    served.facts.push(ScriptRequestFact {
        url: req.url.clone(),
        kind: kind_of(req.resource_type),
        status: None,
        blocked,
    });
    if blocked.is_some() {
        return Err("net::ERR_BLOCKED_BY_CLIENT".to_string());
    }
    let remaining = SCRIPT_REQUEST_TIME.saturating_sub(served.spent);
    let started = Instant::now();
    let outcome = if method == "POST" {
        post(cx, req, remaining)
    } else {
        get(cx, req, &method, remaining)
    };
    served.spent += started.elapsed();
    outcome
}

/// The fact kind of a request, by the resource type the runtime gave it.
fn kind_of(resource_type: &str) -> &'static str {
    match resource_type {
        "XHR" => "xhr",
        "Image" => "dynamic-image",
        "Script" => "dynamic-script",
        _ => "fetch",
    }
}

/// GET (or HEAD, sent as GET) through the audit's backend, which follows redirects with the guard on every hop.
fn get(
    cx: &ProbeCx<'_>,
    req: &SubReq,
    method: &str,
    remaining: Duration,
) -> Result<Fetched, String> {
    let options = FetchOptions {
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms: millis(remaining),
        extra_headers: page_headers(&req.headers),
        ..FetchOptions::default()
    };
    let url = req.url.as_str();
    let answer = cx.rt.block_on(async {
        tokio::time::timeout(remaining, cx.backend.fetch_with_metadata(url, &options)).await
    });
    let metadata = match answer {
        Err(_) => return Err("net::ERR_TIMED_OUT".to_string()),
        Ok(Err(e)) => return Err(format!("net::ERR_FAILED {e}")),
        Ok(Ok(m)) => m,
    };
    let response = metadata.response;
    if response.body.len() > MAX_RESPONSE_BYTES {
        return Err("net::ERR_FAILED response is larger than the render allows".to_string());
    }
    let final_url = metadata.effective_url.unwrap_or_else(|| req.url.clone());
    let redirected = final_url != req.url;
    let body = if method == "HEAD" {
        Vec::new()
    } else {
        response.body
    };
    Ok(Fetched {
        url: final_url,
        status: response.status,
        headers: response.headers,
        body,
        redirected,
    })
}

/// POST: the one request this path sends itself. Requires a live network and `script_post`; guarded before the socket.
fn post(cx: &ProbeCx<'_>, req: &SubReq, remaining: Duration) -> Result<Fetched, String> {
    if !cx.options.live_network {
        return Err("net::ERR_INTERNET_DISCONNECTED".to_string());
    }
    hop_guard::check_url(&req.url)?;
    let url = req.url.clone();
    let headers = page_headers(&req.headers).unwrap_or_default();
    let body = req.body.clone().unwrap_or_default();
    cx.rt.block_on(async {
        match tokio::time::timeout(remaining, send_post(url, headers, body)).await {
            Err(_) => Err("net::ERR_TIMED_OUT".to_string()),
            Ok(outcome) => outcome,
        }
    })
}

/// The POST itself: no cookies, no redirects, the response body capped by `MAX_RESPONSE_BYTES`.
async fn send_post(
    url: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
) -> Result<Fetched, String> {
    use transport::http_types::{HeaderMap, Method};
    let method: Method = "POST".parse().map_err(|_| "bad method".to_string())?;
    let mut hm = HeaderMap::new();
    hm.insert("Accept", webfold::http_header::header_value("*/*"));
    hm.insert(
        "Accept-Encoding",
        webfold::http_header::header_value("identity"),
    );
    hm.insert("Connection", webfold::http_header::header_value("close"));
    for (k, v) in &headers {
        hm.insert(k.as_str(), webfold::http_header::header_value(v.as_str()));
    }
    let client = transport::http_client::Client::builder()
        .redirect(false)
        .build();
    let resp = client
        .request(method, &url)
        .headers(&hm)
        .body(body)
        .send()
        .await
        .map_err(|e| format!("net::ERR_FAILED {e}"))?;
    let status = resp.status().as_u16();
    let out_headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let bytes = resp.bytes().await.to_vec();
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err("net::ERR_FAILED response is larger than the render allows".to_string());
    }
    Ok(Fetched {
        url,
        status,
        headers: out_headers,
        body: bytes,
        redirected: false,
    })
}

/// The page's own headers minus everything that carries or forges a credential or identity. None when none remain.
fn page_headers(headers: &[(String, String)]) -> Option<Vec<(String, String)>> {
    const DROPPED: [&str; 10] = [
        "authorization",
        "proxy-authorization",
        "cookie",
        "cookie2",
        "host",
        "content-length",
        "connection",
        "user-agent",
        "origin",
        "transfer-encoding",
    ];
    let kept: Vec<(String, String)> = headers
        .iter()
        .filter(|(k, _)| !DROPPED.contains(&k.to_ascii_lowercase().as_str()))
        .cloned()
        .collect();
    (!kept.is_empty()).then_some(kept)
}

/// Whole milliseconds of `d`, at least 1.
fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX).max(1)
}
