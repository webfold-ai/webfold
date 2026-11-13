//! Network, Fetch and Storage domains for document requests.
//!
//! webfold's engine fetches one thing over the network: the document of a navigation (and a
//! form submission). It does not fetch sub-resources, and page-script `fetch`/XHR are not wired
//! to the network, so this module reports and intercepts exactly those document requests:
//! `Network.requestWillBeSent` / `responseReceived` / `loadingFinished` / `loadingFailed`,
//! `Network.getResponseBody`, `setExtraHTTPHeaders`, `setUserAgentOverride`, offline and blocked
//! URLs, a cookie jar per browser context, and `Fetch.requestPaused` with `continueRequest`,
//! `fulfillRequest` and `failRequest`.
//!
//! Interception pauses the navigation without blocking the connection: the `Page.navigate`
//! response is deferred (see `Session::defer_response`) and sent when the client decides.

use super::*;
use crate::engine::{DownloadAttr, PendingDownload};
use std::collections::HashMap;
use tokio::sync::OwnedSemaphorePermit;

#[derive(Clone, Default)]
pub(super) struct FetchPattern {
    pub url: String,
    pub resource_type: Option<String>,
    /// `requestStage: "Response"`: the request is held once its response is in.
    pub response_stage: bool,
}

#[derive(Default)]
pub(super) struct NetState {
    pub enabled: bool,
    pub extra_headers: Vec<(String, String)>,
    pub user_agent: Option<String>,
    pub accept_language: Option<String>,
    pub offline: bool,
    pub blocked: Vec<String>,
    pub request_seq: u64,
    /// `requestId -> (body, base64Encoded)` for `Network.getResponseBody`.
    pub bodies: HashMap<String, (String, bool)>,
    /// `requestId -> request body` for `Network.getRequestPostData`.
    pub post_bodies: HashMap<String, String>,
    pub fetch_enabled: bool,
    pub fetch_patterns: Vec<FetchPattern>,
    /// `Fetch.enable` `handleAuthRequests`: an HTTP authentication challenge is the client's to answer.
    pub fetch_handle_auth: bool,
    /// The `Content-Type` of the next form POST when it is not urlencoded (`multipart/form-data; boundary=...`).
    pub next_post_type: Option<String>,
}

/// A document request (navigation or form submission) in progress.
pub(super) struct NavRequest {
    pub id: u64,
    pub url: String,
    pub post: Option<String>,
    pub loader_id: String,
    pub request_id: String,
    pub headers: Vec<(String, String)>,
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    pub permit: OwnedSemaphorePermit,
    /// The `download` attribute of the link this navigation follows, if it has one.
    pub download: Option<DownloadAttr>,
}

/// A navigation held at `Fetch.requestPaused`, waiting for the client.
pub(super) struct PausedNav {
    pub nav: NavRequest,
    /// `(request id, sessionId)` of the deferred `Page.navigate`, once `handle_message` knows it.
    pub reply: Option<(Value, Option<String>)>,
}

/// What the client decided for a paused request.
pub(super) enum Decision {
    Continue {
        url: Option<String>,
        method: Option<String>,
        post: Option<String>,
        headers: Option<Vec<(String, String)>>,
    },
    Fulfill {
        status: u16,
        headers: Vec<(String, String)>,
        /// The response body exactly as the client supplied it.
        body: Vec<u8>,
    },
    Fail(String),
    /// The answer to an authentication challenge (`None`: give up).
    Auth(Option<(String, String)>),
}

/// Result of starting a document request.
pub(super) enum Started {
    Done(Value),
    /// Paused at `Fetch.requestPaused`; the response is sent later.
    Deferred,
}

pub(super) fn glob_matches(pattern: &str, text: &str) -> bool {
    fn go(p: &[char], t: &[char]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some(('*', rest)) => (0..=t.len()).any(|i| go(rest, &t[i..])),
            Some(('?', rest)) => !t.is_empty() && go(rest, &t[1..]),
            Some((c, rest)) => t.first() == Some(c) && go(rest, &t[1..]),
        }
    }
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    go(&p, &t)
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn header_list(v: &Value) -> Vec<(String, String)> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|h| {
                    Some((
                        h["name"].as_str()?.to_string(),
                        h["value"].as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn headers_json(h: &[(String, String)]) -> Value {
    Value::Object(h.iter().map(|(k, v)| (k.clone(), json!(v))).collect())
}

fn error_text_for_reason(reason: &str) -> String {
    let name = match reason {
        "Failed" => "FAILED",
        "Aborted" => "ABORTED",
        "TimedOut" => "TIMED_OUT",
        "AccessDenied" => "ACCESS_DENIED",
        "ConnectionClosed" => "CONNECTION_CLOSED",
        "ConnectionReset" => "CONNECTION_RESET",
        "ConnectionRefused" => "CONNECTION_REFUSED",
        "ConnectionAborted" => "CONNECTION_ABORTED",
        "ConnectionFailed" => "CONNECTION_FAILED",
        "NameNotResolved" => "NAME_NOT_RESOLVED",
        "InternetDisconnected" => "INTERNET_DISCONNECTED",
        "AddressUnreachable" => "ADDRESS_UNREACHABLE",
        "BlockedByClient" => "BLOCKED_BY_CLIENT",
        "BlockedByResponse" => "BLOCKED_BY_RESPONSE",
        _ => "FAILED",
    };
    format!("net::ERR_{name}")
}

/// The request headers a navigation to `url` carries.
async fn request_headers(
    session: &mut Session,
    id: u64,
    url: &str,
    post: bool,
) -> Vec<(String, String)> {
    let ua = session
        .page_state(id)
        .net
        .user_agent
        .clone()
        .unwrap_or_else(|| concat!("webfold/", env!("CARGO_PKG_VERSION")).to_string());
    let mut h = vec![
        ("User-Agent".to_string(), ua),
        (
            "Accept".to_string(),
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8".to_string(),
        ),
    ];
    if let Some(l) = session.page_state(id).net.accept_language.clone() {
        h.push(("Accept-Language".to_string(), l));
    }
    if post {
        let ty = session
            .page_state(id)
            .net
            .next_post_type
            .take()
            .unwrap_or_else(|| "application/x-www-form-urlencoded".to_string());
        h.push(("Content-Type".to_string(), ty));
    }
    for (k, v) in session.page_state(id).net.extra_headers.clone() {
        h.retain(|(hk, _)| !hk.eq_ignore_ascii_case(&k));
        h.push((k, v));
    }
    let ctx = session.context_of(id);
    if let Some(c) = session
        .contexts
        .get(&ctx)
        .and_then(|c| c.cookies.header_for(url))
    {
        h.push(("Cookie".to_string(), c));
    }
    h
}

fn emit_will_be_sent(session: &Session, nav: &NavRequest) {
    session.emit_event(
        "Network.requestWillBeSent",
        json!({
            "requestId": nav.request_id,
            "loaderId": nav.loader_id,
            "documentURL": nav.url,
            "request": {
                "url": nav.url,
                "method": if nav.post.is_some() { "POST" } else { "GET" },
                "headers": headers_json(&nav.headers),
                "initialPriority": "VeryHigh",
                "referrerPolicy": "strict-origin-when-cross-origin",
                "hasPostData": nav.post.is_some(),
                "postData": nav.post,
            },
            "timestamp": monotonic_seconds(),
            "wallTime": epoch_millis() / 1000.0,
            "initiator": {"type": "other"},
            "type": "Document",
            "frameId": nav.id.to_string(),
            "hasUserGesture": false,
        }),
    );
}

fn emit_failed(session: &Session, nav: &NavRequest, error_text: &str, canceled: bool) {
    session.emit_event(
        "Network.loadingFailed",
        json!({
            "requestId": nav.request_id,
            "timestamp": monotonic_seconds(),
            "type": "Document",
            "errorText": error_text,
            "canceled": canceled,
        }),
    );
}

/// Begin a document request: announce it, apply offline / blocked-URL rules, and either run it
/// or pause it for the client's `Fetch.*` decision.
pub(super) async fn start_document_request(
    session: &mut Session,
    id: u64,
    url: &str,
    post: Option<String>,
    loader_id: String,
    permit: OwnedSemaphorePermit,
    download: Option<DownloadAttr>,
) -> Result<Started, (i64, String)> {
    let seq = {
        let net = &mut session.page_state(id).net;
        net.request_seq += 1;
        net.request_seq
    };
    // a navigation's request id is its loader id, as in Chromium: clients tie the document response to the load by it
    let _ = seq;
    let request_id = loader_id.clone();
    let headers = request_headers(session, id, url, post.is_some()).await;
    let nav = NavRequest {
        id,
        url: url.to_string(),
        post,
        loader_id,
        request_id,
        headers,
        permit,
        download,
    };
    if session.page_state(id).net.enabled {
        emit_will_be_sent(session, &nav);
    }
    let (offline, blocked, paused) = {
        let net = &session.page_state(id).net;
        let blocked = net.blocked.iter().any(|p| glob_matches(p, url));
        let paused = net.fetch_enabled
            && (net.fetch_patterns.is_empty()
                || net.fetch_patterns.iter().any(|p| {
                    !p.response_stage
                        && glob_matches(if p.url.is_empty() { "*" } else { &p.url }, url)
                        && p.resource_type.as_deref().map_or(true, |t| t == "Document")
                }));
        (net.offline, blocked, paused)
    };
    if offline {
        return finish_failed(session, nav, "net::ERR_INTERNET_DISCONNECTED")
            .await
            .map(Started::Done);
    }
    if blocked {
        return finish_failed(session, nav, "net::ERR_BLOCKED_BY_CLIENT")
            .await
            .map(Started::Done);
    }
    if paused {
        let fetch_id = format!("fetch-{}", nav.request_id);
        session.emit_event(
            "Fetch.requestPaused",
            json!({
                "requestId": fetch_id,
                "request": {
                    "url": nav.url,
                    "method": if nav.post.is_some() { "POST" } else { "GET" },
                    "headers": headers_json(&nav.headers),
                    "initialPriority": "VeryHigh",
                    "referrerPolicy": "strict-origin-when-cross-origin",
                    "hasPostData": nav.post.is_some(),
                    "postData": nav.post,
                },
                "frameId": nav.id.to_string(),
                "resourceType": "Document",
                "networkId": nav.request_id,
            }),
        );
        session
            .paused
            .insert(fetch_id.clone(), PausedNav { nav, reply: None });
        session.last_paused = Some(fetch_id);
        return Ok(Started::Deferred);
    }
    execute(
        session,
        nav,
        Decision::Continue {
            url: None,
            method: None,
            post: None,
            headers: None,
        },
    )
    .await
    .map(Started::Done)
}

async fn finish_failed(
    session: &mut Session,
    nav: NavRequest,
    error_text: &str,
) -> Result<Value, (i64, String)> {
    let id = nav.id;
    if session.page_state(id).net.enabled {
        emit_failed(session, &nav, error_text, false);
    }
    domains::log_entry(
        session,
        id,
        2,
        "error",
        &format!("Failed to load resource: {error_text}"),
        &nav.url,
    );
    session.emit_nav_event(
        id,
        held::nav::FRAME_STOPPED_LOADING,
        "Page.frameStoppedLoading",
        json!({"frameId": id.to_string()}),
    );
    Ok(json!({
        "frameId": id.to_string(),
        "loaderId": nav.loader_id,
        "errorText": error_text,
    }))
}

/// What a document request received: a document to commit, or a download to save.
enum Received {
    Document(String),
    Download(PendingDownload),
}

/// The `Network` events of a response that was received: `responseReceived` and
/// `loadingFinished`, while `Network` is enabled.
fn emit_response(
    session: &mut Session,
    id: u64,
    nav: &NavRequest,
    status: u16,
    headers: &[(String, String)],
    encoded_len: usize,
) {
    if !session.page_state(id).net.enabled {
        return;
    }
    let mime = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.split(';').next().unwrap_or("").trim().to_string())
        .unwrap_or_else(|| "text/html".to_string());
    session.emit_event(
        "Network.responseReceived",
        json!({
            "requestId": nav.request_id,
            "loaderId": nav.loader_id,
            "timestamp": monotonic_seconds(),
            "type": "Document",
            "response": {
                "url": nav.url,
                "status": status,
                "statusText": "",
                "headers": headers_json(headers),
                "mimeType": mime,
                "connectionReused": false,
                "connectionId": 0,
                "encodedDataLength": encoded_len,
                "securityState": if nav.url.starts_with("https") { "secure" } else { "insecure" },
                "protocol": "http/1.1",
            },
            "frameId": id.to_string(),
        }),
    );
    session.emit_event(
        "Network.loadingFinished",
        json!({
            "requestId": nav.request_id,
            "timestamp": monotonic_seconds(),
            "encodedDataLength": encoded_len,
        }),
    );
}

/// Run the request according to `decision` and finish the navigation. A response that is a
/// download commits no document (`domains::finish_download`); a document is committed, with
/// its `init` lifecycle event (`init` is a commit event, so a download never sends it).
pub(super) async fn execute(
    session: &mut Session,
    mut nav: NavRequest,
    decision: Decision,
) -> Result<Value, (i64, String)> {
    let id = nav.id;
    let frame_id = id.to_string();
    let (status, resp_headers, outcome) = match decision {
        Decision::Fail(reason) => {
            return finish_failed(session, nav, &error_text_for_reason(&reason)).await;
        }
        // a document request is never held at an authentication challenge
        Decision::Auth(_) => return finish_failed(session, nav, "net::ERR_ABORTED").await,
        Decision::Fulfill {
            status,
            headers,
            body,
        } => {
            // The same download classification as a fetched response: an attachment, a
            // non-renderable type or an honoured `download` attribute is saved, byte for byte.
            let text = String::from_utf8_lossy(&body).into_owned();
            let mut engine = session.engine.lock().await;
            let r = engine
                .receive_response(
                    id,
                    &nav.url,
                    body,
                    status,
                    headers.clone(),
                    nav.download.clone(),
                )
                .await;
            let outcome = r.map(|download| match download {
                Some(download) => Received::Download(download),
                None => Received::Document(text),
            });
            (status, headers, outcome)
        }
        Decision::Continue {
            url,
            method,
            post,
            headers,
        } => {
            if let Some(u) = url {
                nav.url = u;
            }
            if let Some(m) = method {
                if m.eq_ignore_ascii_case("POST") {
                    nav.post = Some(post.clone().unwrap_or_default());
                } else {
                    nav.post = None;
                }
            } else if let Some(p) = post {
                nav.post = Some(p);
            }
            if let Some(h) = headers {
                nav.headers = h;
            }
            // cookies the page may read via document.cookie
            let ctx = session.context_of(id);
            let visible = session
                .contexts
                .get(&ctx)
                .map(|c| c.cookies.document_visible(&nav.url))
                .unwrap_or_default();
            let extras = (
                nav.headers.clone(),
                session.page_state(id).net.user_agent.clone(),
            );
            push_env_for(session, id, &nav.url).await;
            let mut engine = session.engine.lock().await;
            engine.set_page_cookies(id, visible);
            engine.set_request_extras(id, extras.0, extras.1);
            engine.set_download_attr(id, nav.download.clone());
            let r = match &nav.post {
                Some(b) => engine.goto_post_async(id, &nav.url, b).await,
                None => engine.goto_async(id, &nav.url).await,
            };
            engine.set_download_attr(id, None);
            match (engine.take_download(id), r) {
                // The response is the download's own: the page's previous document is not it.
                (Some(download), _) => (
                    download.status,
                    download.headers.clone(),
                    Ok(Received::Download(download)),
                ),
                (None, r) => {
                    let status = engine.page_status(id).unwrap_or(0);
                    let headers = engine.page_headers(id).unwrap_or_default();
                    let outcome = r.map(|_| Received::Document(engine.response_body(id)));
                    (status, headers, outcome)
                }
            }
        }
    };
    match outcome {
        Err(e) => {
            let text = net_error_text(&e);
            finish_failed(session, nav, text).await
        }
        Ok(Received::Download(download)) => {
            // cookies from the response, as for a document
            absorb_cookies(session, id, &nav.url, &resp_headers).await;
            let encoded = download.body.len();
            emit_response(session, id, &nav, status, &resp_headers, encoded);
            domains::finish_download(session, id, &frame_id, &nav.loader_id, download).await
        }
        Ok(Received::Document(body)) => {
            // cookies from the response, then whatever page script wrote to document.cookie
            absorb_cookies(session, id, &nav.url, &resp_headers).await;
            let encoded = body.len();
            emit_response(session, id, &nav, status, &resp_headers, encoded);
            session
                .page_state(id)
                .net
                .bodies
                .insert(nav.request_id.clone(), (body, false));
            session.emit_lifecycle(id, &frame_id, &nav.loader_id, held::nav::INIT);
            // The committed document's URL is where redirects ended, not where the request began.
            let final_url = session
                .engine
                .lock()
                .await
                .page_url(id)
                .filter(|u| !u.is_empty())
                .map_or_else(|| nav.url.clone(), str::to_string);
            emit_load_events(
                session,
                id,
                &final_url,
                &nav.loader_id,
                LoadKind::NewDocument,
            );
            flush_page_events(session, id).await;
            Ok(json!({
                "frameId": frame_id,
                "loaderId": nav.loader_id,
                "errorText": Value::Null,
                "responseCode": status,
                "responseHeaders": resp_headers
                    .iter()
                    .map(|(name, value)| json!({"name": name, "value": value}))
                    .collect::<Vec<_>>(),
            }))
        }
    }
}

/// Store the response's `Set-Cookie` headers and `document.cookie` writes in the jar. Each
/// `document.cookie` write is applied for the document that made it, which is not `url` when
/// it was queued before this navigation.
pub(super) async fn absorb_cookies(
    session: &mut Session,
    id: u64,
    url: &str,
    headers: &[(String, String)],
) {
    let ctx = session.context_of(id);
    let writes = session.engine.lock().await.take_page_cookie_writes(id);
    let Some(context) = session.contexts.get_mut(&ctx) else {
        return;
    };
    // Cookies the cookie rules exclude (`held::cookie_verdict`), reported after the jar is done.
    let mut excluded: Vec<(String, String, String, String)> = Vec::new();
    let mut apply = |c: cookies::Cookie, origin: &str, context: &mut BrowserContext| {
        let issue = (
            c.name.clone(),
            c.domain.clone(),
            c.path.clone(),
            origin.to_string(),
        );
        let same_site_none = c.same_site.as_deref() == Some("None");
        match held::cookie_verdict(c.secure, same_site_none, held::origin_is_secure(origin)) {
            0 => context.cookies.set(c),
            1 => excluded.push(issue),
            _ => {}
        }
    };
    for (k, v) in headers {
        if k.eq_ignore_ascii_case("set-cookie") {
            if let Some(c) = cookies::parse_set_cookie(v, url) {
                apply(c, url, context);
            }
        }
    }
    // document.cookie writes, in write order, with their attributes. The same rules apply as to
    // Set-Cookie, and a script write never sets an HttpOnly cookie.
    for (origin, raw) in writes {
        if !origin.starts_with("http") {
            continue;
        }
        if let Some(mut c) = cookies::parse_set_cookie(&raw, &origin) {
            c.http_only = false;
            apply(c, &origin, context);
        }
    }
    for (name, domain, path, cookie_url) in excluded {
        domains::audit_issue(
            session,
            id,
            json!({
                "code": "CookieIssue",
                "details": {
                    "cookieIssueDetails": {
                        "cookie": { "name": name, "path": path, "domain": domain },
                        "cookieWarningReasons": [],
                        "cookieExclusionReasons": ["ExcludeSameSiteNoneInsecure"],
                        "operation": "SetCookie",
                        "siteForCookies": url,
                        "cookieUrl": cookie_url,
                    }
                }
            }),
        );
    }
}

/// Fold `document.cookie` writes made by page script after load into the jar.
#[cfg(test)]
pub(super) async fn sync_document_cookies(session: &mut Session, id: u64) {
    let url = session_url(session, id).await;
    if url.starts_with("http") {
        absorb_cookies(session, id, &url, &[]).await;
    }
}

// ───────────────────────────── protocol methods ──────────────────────────────

pub(super) fn network_enable(session: &mut Session) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    session.page_state(id).net.enabled = true;
    Ok(empty())
}

pub(super) fn network_disable(session: &mut Session) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    session.page_state(id).net.enabled = false;
    Ok(empty())
}

pub(super) fn network_set_extra_http_headers(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let headers = params["headers"]
        .as_object()
        .ok_or((-32602, "missing headers".to_string()))?;
    session.page_state(id).net.extra_headers = headers
        .iter()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
        .collect();
    Ok(empty())
}

pub(super) async fn set_user_agent(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let ua = params["userAgent"]
        .as_str()
        .ok_or((-32602, "missing userAgent".to_string()))?;
    let accept_language = params["acceptLanguage"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let ua = (!ua.is_empty()).then(|| ua.to_string());
    {
        let net = &mut session.page_state(id).net;
        net.user_agent.clone_from(&ua);
        net.accept_language = accept_language;
    }
    // navigator.userAgent follows
    session.engine.lock().await.set_user_agent_override(id, ua);
    Ok(empty())
}

pub(super) fn network_set_blocked_urls(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    session.page_state(id).net.blocked = params["urls"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|u| u.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default();
    Ok(empty())
}

pub(super) fn network_emulate_conditions(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    session.page_state(id).net.offline = params["offline"].as_bool().unwrap_or(false);
    Ok(empty())
}

pub(super) fn network_get_request_post_data(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let rid = params["requestId"]
        .as_str()
        .ok_or((-32602, "missing requestId".to_string()))?;
    let post = session
        .page_state(id)
        .net
        .post_bodies
        .get(rid)
        .cloned()
        .ok_or((-32000, "No post data available for the request".to_string()))?;
    Ok(json!({"postData": post, "base64Encoded": false}))
}

pub(super) fn network_get_response_body(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let rid = params["requestId"]
        .as_str()
        .ok_or((-32602, "missing requestId".to_string()))?;
    let (body, b64) = session.page_state(id).net.bodies.get(rid).cloned().ok_or((
        -32000,
        "No resource with given identifier found".to_string(),
    ))?;
    Ok(json!({"body": body, "base64Encoded": b64}))
}

pub(super) fn fetch_enable(session: &mut Session, params: &Value) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let patterns: Vec<FetchPattern> = params["patterns"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|p| FetchPattern {
                    url: p["urlPattern"].as_str().unwrap_or("*").to_string(),
                    resource_type: p["resourceType"].as_str().map(ToString::to_string),
                    response_stage: p["requestStage"].as_str() == Some("Response"),
                })
                .collect()
        })
        .unwrap_or_default();
    let net = &mut session.page_state(id).net;
    net.fetch_enabled = true;
    net.fetch_patterns = patterns;
    net.fetch_handle_auth = params["handleAuthRequests"].as_bool().unwrap_or(false);
    Ok(empty())
}

pub(super) fn fetch_disable(session: &mut Session) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let net = &mut session.page_state(id).net;
    net.fetch_enabled = false;
    net.fetch_patterns.clear();
    Ok(empty())
}

/// Resume a paused navigation with `decision` and send the deferred `Page.navigate` response.
async fn resume(
    session: &mut Session,
    params: &Value,
    decision: Decision,
) -> Result<Value, (i64, String)> {
    let fetch_id = params["requestId"]
        .as_str()
        .ok_or((-32602, "missing requestId".to_string()))?
        .to_string();
    if let Some(rest) = fetch_id.strip_prefix("fetch-sub-") {
        let (page, token) = rest
            .split_once('-')
            .and_then(|(p, t)| Some((p.parse::<u64>().ok()?, t.parse::<u64>().ok()?)))
            .ok_or((-32602, "Invalid InterceptionId.".to_string()))?;
        let d = match decision {
            Decision::Continue {
                url,
                method,
                post,
                headers,
            } => super::PausedDecision::Continue {
                url,
                method,
                post,
                headers,
            },
            Decision::Fulfill {
                status,
                headers,
                body,
            } => super::PausedDecision::Fulfill {
                status,
                headers,
                body,
            },
            Decision::Fail(r) => super::PausedDecision::Fail(r),
            Decision::Auth(a) => super::PausedDecision::Auth(a),
        };
        return if pw::glue::settle_paused_request(session, page, token, d).await {
            Ok(empty())
        } else {
            Err((-32602, "Invalid InterceptionId.".to_string()))
        };
    }
    let paused = session
        .paused
        .remove(&fetch_id)
        .ok_or((-32602, "Invalid InterceptionId.".to_string()))?;
    let saved_target = session.target_id.clone();
    session.target_id = Some(paused.nav.id.to_string());
    let result = execute(session, paused.nav, decision).await;
    session.target_id = saved_target;
    if let Some((req_id, sid)) = paused.reply {
        let mut msg = match &result {
            Ok(v) => json!({"id": req_id, "result": v}),
            Err((code, m)) => json!({"id": req_id, "error": {"code": code, "message": m}}),
        };
        if let Some(s) = sid {
            msg["sessionId"] = json!(s);
        }
        let _ = session.event_tx.send(msg);
    }
    result.map(|_| empty())
}

pub(super) async fn fetch_continue_request(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let post = params["postData"]
        .as_str()
        .and_then(b64_decode)
        .map(|b| String::from_utf8_lossy(&b).into_owned());
    let headers = params
        .get("headers")
        .filter(|h| h.is_array())
        .map(header_list);
    resume(
        session,
        params,
        Decision::Continue {
            url: params["url"].as_str().map(ToString::to_string),
            method: params["method"].as_str().map(ToString::to_string),
            post,
            headers,
        },
    )
    .await
}

pub(super) async fn fetch_fulfill_request(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let status = params["responseCode"]
        .as_u64()
        .ok_or((-32602, "missing responseCode".to_string()))? as u16;
    let headers = header_list(&params["responseHeaders"]);
    let body = match params["body"].as_str() {
        Some(b) => b64_decode(b).ok_or((-32602, "Invalid body: not base64".to_string()))?,
        None => Vec::new(),
    };
    resume(
        session,
        params,
        Decision::Fulfill {
            status,
            headers,
            body,
        },
    )
    .await
}

/// `Fetch.continueResponse`: let a request held at the response stage through as it came.
pub(super) async fn fetch_continue_response(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    resume(
        session,
        params,
        Decision::Continue {
            url: None,
            method: None,
            post: None,
            headers: None,
        },
    )
    .await
}

/// `Fetch.continueWithAuth`: answer an authentication challenge.
pub(super) async fn fetch_continue_with_auth(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let answer = &params["authChallengeResponse"];
    let creds =
        match answer["response"].as_str() {
            Some("ProvideCredentials") => Some((
                answer["username"].as_str().unwrap_or("").to_string(),
                answer["password"].as_str().unwrap_or("").to_string(),
            )),
            Some("Default" | "CancelAuth") => None,
            _ => return Err((
                -32602,
                "authChallengeResponse.response must be Default, CancelAuth or ProvideCredentials"
                    .to_string(),
            )),
        };
    resume(session, params, Decision::Auth(creds)).await
}

/// The body of a request held at the response stage, for `Fetch.getResponseBody` / `Fetch.takeResponseBodyAsStream`.
async fn held_response_body(
    session: &mut Session,
    params: &Value,
) -> Result<Vec<u8>, (i64, String)> {
    let fetch_id = params["requestId"]
        .as_str()
        .ok_or((-32602, "missing requestId".to_string()))?;
    let invalid = || (-32602, "Invalid InterceptionId.".to_string());
    let rest = fetch_id.strip_prefix("fetch-sub-").ok_or_else(invalid)?;
    let (page, token) = rest
        .split_once('-')
        .and_then(|(p, t)| Some((p.parse::<u64>().ok()?, t.parse::<u64>().ok()?)))
        .ok_or_else(invalid)?;
    pw::glue::paused_response_body(session, page, token)
        .await
        .ok_or((
            -32000,
            "Can only get response body on HeadersReceived pattern matched requests.".to_string(),
        ))
}

pub(super) async fn fetch_get_response_body(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let body = held_response_body(session, params).await?;
    Ok(json!({"body": pw::base64(&body), "base64Encoded": true}))
}

pub(super) async fn fetch_take_response_body_as_stream(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let body = held_response_body(session, params).await?;
    Ok(json!({"stream": super::extras::new_stream(session, body)}))
}

pub(super) async fn fetch_fail_request(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let reason = params["errorReason"]
        .as_str()
        .ok_or((-32602, "missing errorReason".to_string()))?
        .to_string();
    resume(session, params, Decision::Fail(reason)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_globs() {
        assert!(glob_matches("*", "http://a/b"));
        assert!(glob_matches("http://a/*", "http://a/b/c"));
        assert!(glob_matches("*.html", "http://a/x.html"));
        assert!(glob_matches("http://a/?", "http://a/x"));
        assert!(!glob_matches("http://a/?", "http://a/xy"));
        assert!(!glob_matches("http://b/*", "http://a/x"));
    }

    #[test]
    fn base64_round_trip() {
        assert_eq!(b64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(b64_decode("").unwrap(), b"");
        assert!(b64_decode("a$b").is_none());
    }
}
