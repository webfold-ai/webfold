//! flaresolverr — a FlareSolverr-compatible HTTP API (`POST /v1`) served by webfold's own
//! native browser engine, in place of a spawned Chromium + Selenium process
//! (github.com/FlareSolverr/FlareSolverr). Same wire contract as upstream, so Sonarr/Radarr/
//! Jackett/Prowlarr point at this unmodified — swap the base URL, nothing else changes.
//!
//! Challenge solving has two layers, tried in order per retry:
//!   1. Real script execution — `try_solve_via_js_engine` runs the challenge page's inline
//!      `<script>`s through `webfold::engine::Engine`'s actual lift→fold→eval pipeline
//!      (lift.rs/substrate.rs/syscall.rs) and captures whatever `document.cookie` writes land.
//!      Proven to work end-to-end in this file's tests, for scripts the lift step can parse.

#![allow(
    dead_code,
    unused_variables,
    unused_assignments,
    unused_imports,
    clippy::all
)]
//!   2. Stealth + cookie replay — `navigate_with_retry` falls back to webfold's TLS/JA3 +
//!      fingerprint spoofing (stealth.rs) with backoff, which is what actually resolves
//!      reputation-keyed "I'm Under Attack Mode" challenges.
//! Stated honestly: neither layer executes a genuine Cloudflare Turnstile challenge yet.
//! `syscall.rs`'s `wasm.instantiate`/`wasm.call` now run real WASM bytecode (2026-09-21 — they
//! were placeholder strings before, regardless of what module was named), but nothing on the
//! `engine.rs` side yet hex-encodes a real fetched WASM binary and drives it through that path —
//! `Engine::wasm_sandbox` still takes a bare module-name `&str`, not bytes. A lift/eval failure
//! in layer 1 is expected, not a bug, and falls straight through to layer 2. Closing the
//! remaining half (real bytes in, from an actual `fetch()` + `WebAssembly.instantiate()` in the
//! challenge page) is tracked in webfold/TEMP_INSTRU.md.

use std::collections::HashMap; // LOOP-EXEMPT: get_mut/remove/retain needed for session lifecycle (mirrors headless::Browser's own `contexts` field)
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;
use transport::http_types::header;
use webfold::engine::Engine;
use webfold::headless::{BrowserConfig, BrowserContext};
use webfold::metrics::{Counter, Gauge, Registry};
use webfold::router::{Method, Request, Response, Router, StatusCode};
use webfold::stealth::StealthConfig;
use wirefold::codec::syntax::{parse_surface, render_surface, Atom, Surface, SyntaxTerm as Json};

const VERSION: &str = concat!("webfold-flaresolverr/", env!("CARGO_PKG_VERSION"));
const DEFAULT_MAX_TIMEOUT_MS: u64 = 60_000;
const SESSION_REAP_INTERVAL: Duration = Duration::from_secs(60);

fn listener_host(configured: Option<String>) -> String {
    configured.unwrap_or_else(|| "127.0.0.1".to_string())
}

// ─────────────────────────────────────────────────────────────────────────────
// §1. SESSION STORE — session id → persistent BrowserContext, with an optional TTL for
//     sessions implicitly created via `request.get`'s `session_ttl_minutes` (sessions made via
//     `sessions.create` have no TTL — upstream keeps those alive until explicitly destroyed).
// ─────────────────────────────────────────────────────────────────────────────

struct SessionEntry {
    /// The context sits behind its *own* mutex rather than being borrowed out of the global map
    /// lock: a navigation is an `.await` that can take seconds (challenge retries, backoff), and
    /// holding the map lock across it would stall every other session's request. Cloning this
    /// `Arc` under the map lock releases the map lock immediately; the per-session lock then
    /// serializes two requests for the *same* session, which is the ordering the map lock used
    /// to provide for free. `last_used`/`ttl` stay outside that lock so the reaper can sweep
    /// without waiting behind an in-flight navigation.
    ctx: Arc<Mutex<BrowserContext>>,
    last_used: Instant,
    ttl: Option<Duration>,
}

#[derive(Clone)]
struct SessionStore(Arc<Mutex<HashMap<String, SessionEntry>>>); // LOOP-EXEMPT: see import above

impl SessionStore {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(HashMap::new()))) // LOOP-EXEMPT: see import above
    }

    /// Periodically evict TTL'd sessions whose `last_used` has aged past their `ttl`. Sessions
    /// with `ttl: None` (from `sessions.create`) are never swept here. Takes an explicit
    /// `Handle` rather than the bare `tokio::spawn` — this is called from synchronous `main()`
    /// code between two `rt.block_on` calls, where there's no ambient runtime context for
    /// `tokio::spawn` to find (it panics with "no reactor running" there).
    fn spawn_reaper(&self, handle: &tokio::runtime::Handle, sessions_active: Gauge) {
        let store = self.clone();
        handle.spawn(async move {
            loop {
                tokio::time::sleep(SESSION_REAP_INTERVAL).await;
                let mut guard = store.0.lock().await;
                let before = guard.len();
                guard.retain(|_, e| e.ttl.is_none_or(|ttl| e.last_used.elapsed() < ttl));
                let reaped = before - guard.len();
                sessions_active.set(guard.len() as i64);
                if reaped > 0 {
                    eprintln!("flaresolverr: reaped {reaped} expired session(s)");
                }
            }
        });
    }
}

fn new_context(id: impl Into<String>, proxy: Option<String>) -> BrowserContext {
    let mut config = BrowserConfig::new().stealth(true);
    if let Some(p) = proxy {
        config = config.proxy(p);
    }
    BrowserContext::new(id, config, Arc::new(AtomicU64::new(1)))
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. METRICS — PROMETHEUS_ENABLED gates a second listener on PROMETHEUS_PORT (default 8192),
//     matching upstream's separate-port behavior rather than mounting /metrics on the main API.
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Clone)]
struct Metrics {
    requests_total: Counter,
    challenges_detected_total: Counter,
    challenges_solved_total: Counter,
    js_engine_cookie_captures_total: Counter,
    sessions_active: Gauge,
}

impl Metrics {
    fn new(registry: &Registry) -> Self {
        Self {
            requests_total: registry.counter("flaresolverr_requests_total"),
            challenges_detected_total: registry.counter("flaresolverr_challenges_detected_total"),
            challenges_solved_total: registry.counter("flaresolverr_challenges_solved_total"),
            js_engine_cookie_captures_total: registry
                .counter("flaresolverr_js_engine_cookie_captures_total"),
            sessions_active: registry.gauge("flaresolverr_sessions_active"),
        }
    }
}

#[derive(Clone)]
struct AppState {
    store: SessionStore,
    metrics: Metrics,
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. REQUEST PARSING — untyped JSON walk (upstream's field casing is inconsistent:
//     `maxTimeout`/`postData` alongside `session_ttl_minutes`, so a derive-macro struct with
//     Rust-identifier field names can't match the wire shape without a rename attribute this
//     crate's `#[derive(Term)]` doesn't have; small manual accessors give exact control instead)
// ─────────────────────────────────────────────────────────────────────────────

struct FlareRequest {
    cmd: String,
    url: Option<String>,
    session: Option<String>,
    session_ttl_minutes: Option<u64>,
    max_timeout_ms: u64,
    return_only_cookies: bool,
    return_screenshot: bool,
    post_data: Option<String>,
    proxy_url: Option<String>,
    request_cookies: Vec<(String, String)>,
}

fn obj_get<'a>(t: &'a Json, key: &str) -> Option<&'a Json> {
    match t {
        Json::Bu(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

fn as_str(t: &Json) -> Option<&str> {
    match t {
        Json::B(Atom::Str(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn as_bool(t: &Json) -> Option<bool> {
    match t {
        Json::B(Atom::Bool(b)) => Some(*b),
        _ => None,
    }
}

fn as_u64(t: &Json) -> Option<u64> {
    match t {
        Json::B(Atom::Num(s)) => s.parse().ok(),
        _ => None,
    }
}

fn as_array(t: &Json) -> Option<&[Json]> {
    match t {
        Json::Fourth(v) => Some(v.as_slice()),
        _ => None,
    }
}

fn parse_request(body: &[u8]) -> Result<FlareRequest, String> {
    let text = std::str::from_utf8(body).map_err(|e| format!("body is not UTF-8: {e}"))?;
    if text.trim().is_empty() {
        return Err("empty request body".to_string());
    }
    let term = parse_surface(Surface::Json, text).map_err(|e| format!("invalid JSON: {e:?}"))?;
    let cmd = obj_get(&term, "cmd")
        .and_then(as_str)
        .unwrap_or_default()
        .to_string();
    let url = obj_get(&term, "url").and_then(as_str).map(String::from);
    let session = obj_get(&term, "session").and_then(as_str).map(String::from);
    let session_ttl_minutes = obj_get(&term, "session_ttl_minutes").and_then(as_u64);
    let max_timeout_ms = obj_get(&term, "maxTimeout")
        .and_then(as_u64)
        .unwrap_or(DEFAULT_MAX_TIMEOUT_MS);
    let return_only_cookies = obj_get(&term, "returnOnlyCookies")
        .and_then(as_bool)
        .unwrap_or(false);
    let return_screenshot = obj_get(&term, "returnScreenshot")
        .and_then(as_bool)
        .unwrap_or(false);
    let post_data = obj_get(&term, "postData")
        .and_then(as_str)
        .map(String::from);
    let proxy_url = obj_get(&term, "proxy")
        .and_then(|p| obj_get(p, "url"))
        .and_then(as_str)
        .map(String::from);
    let request_cookies = obj_get(&term, "cookies")
        .and_then(as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|c| {
                    let name = obj_get(c, "name").and_then(as_str)?;
                    let value = obj_get(c, "value").and_then(as_str)?;
                    Some((name.to_string(), value.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(FlareRequest {
        cmd,
        url,
        session,
        session_ttl_minutes,
        max_timeout_ms,
        return_only_cookies,
        return_screenshot,
        post_data,
        proxy_url,
        request_cookies,
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// §4. RESPONSE BUILDING
// ─────────────────────────────────────────────────────────────────────────────

fn str_v(s: impl Into<String>) -> Json {
    Json::B(Atom::Str(s.into()))
}
fn num_v(n: i64) -> Json {
    Json::B(Atom::Num(n.to_string()))
}
fn bool_v(b: bool) -> Json {
    Json::B(Atom::Bool(b))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn json_response(status: StatusCode, v: Json) -> Response {
    Response::new(status, render_surface(&v, Surface::Json)).with_header(
        header::CONTENT_TYPE,
        webfold::http_header::header_value("application/json"),
    )
}

fn error_response(message: impl Into<String>, start: i64) -> Response {
    json_response(
        StatusCode::OK,
        Json::Bu(vec![
            ("status".into(), str_v("error")),
            ("message".into(), str_v(message.into())),
            ("startTimestamp".into(), num_v(start)),
            ("endTimestamp".into(), num_v(now_ms())),
            ("version".into(), str_v(VERSION)),
        ]),
    )
}

/// A cookie as reported back to the caller. Built from the session's simple name→value jar
/// (`BrowserContext::cookies()`), so `domain`/`path`/`expires`/`secure`/`httpOnly` are
/// reasonable per-request defaults rather than values actually parsed off each `Set-Cookie` —
/// the jar doesn't retain those attributes. Stated honestly rather than faked as tracked.
fn cookie_json(name: &str, value: &str, host: &str, secure: bool) -> Json {
    Json::Bu(vec![
        ("name".into(), str_v(name)),
        ("value".into(), str_v(value)),
        ("domain".into(), str_v(host)),
        ("path".into(), str_v("/")),
        ("expires".into(), num_v(-1)),
        ("size".into(), num_v((name.len() + value.len()) as i64)),
        ("httpOnly".into(), bool_v(false)),
        ("secure".into(), bool_v(secure)),
        ("session".into(), bool_v(true)),
        ("sameSite".into(), str_v("None")),
    ])
}

/// The UA actually sent on the wire — `goto`/`navigate_async` compute this internally from the
/// stealth profile but don't store it back onto `Page`/`BrowserConfig`, so it's recomputed the
/// same way here rather than reporting the unspoofed default (a caller replays this UA on its
/// own follow-up requests to the target; sending the wrong one would mismatch the fingerprint
/// that actually solved the challenge).
fn effective_user_agent(ctx: &BrowserContext) -> String {
    if ctx.config.stealth.is_enabled() {
        ctx.config.stealth.user_agent()
    } else {
        ctx.config.user_agent.clone()
    }
}

fn host_of(url: &str) -> String {
    let s = url.find("://").map(|p| p + 3).unwrap_or(0);
    let e = url[s..].find('/').map(|p| s + p).unwrap_or(url.len());
    url[s..e].to_string()
}

// ─────────────────────────────────────────────────────────────────────────────
// §5. CHALLENGE DETECTION + SOLVING
// ─────────────────────────────────────────────────────────────────────────────

fn looks_like_challenge(html: &str, status: u16) -> bool {
    webfold::is_challenge_page(status, html)
}

/// Parse `set-cookie` response headers into (name, value) pairs — first `name=value` segment
/// of each header, attributes (`Domain=`, `Path=`, `Expires=`, …) discarded.
fn parse_set_cookies(headers: &[(String, String)]) -> Vec<(String, String)> {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
        .filter_map(|(_, v)| v.split(';').next())
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect()
}

/// Layer 1 of challenge solving: actually run the page's inline `<script>`s through
/// `webfold::engine::Engine` (a SEPARATE fetch+parse+run from the plain `headless::Page` fetch
/// below — `engine::Page` and `headless::Page` are different substrates, not sharing state by
/// design) and pull out whatever `document.cookie` ended up set. A lift/eval error is expected
/// for anything beyond the interpreter's JS subset (real Turnstile, most likely) and is treated
/// as "nothing captured," not a hard failure — the caller falls back to layer 2 either way.
async fn try_solve_via_js_engine(stealth: &StealthConfig, url: &str) -> Vec<(String, String)> {
    let mut engine = Engine::new().with_stealth(stealth.clone());
    let page_id = engine.new_page(url);
    match engine.goto_async(page_id, url).await {
        Ok(_) => engine.page_cookies(page_id),
        Err(_) => Vec::new(),
    }
}

/// Navigate `url` in `ctx`, retrying while the response looks like an anti-bot challenge page,
/// bounded by `max_timeout_ms`. On each detected challenge, tries layer 1 (real JS execution)
/// before backing off and retrying the plain fetch (layer 2: stealth + whatever cookies either
/// layer has accumulated in the jar so far — a session that already solved a challenge replays
/// those cookies on later calls via the `Cookie:` header built each iteration below).
struct NavigationOutcome {
    page_id: u64,
    challenge_solved: bool,
}

async fn navigate_with_retry(
    ctx: &mut BrowserContext,
    url: &str,
    post_data: Option<&str>,
    request_cookies: &[(String, String)],
    max_timeout_ms: u64,
    metrics: &Metrics,
) -> Result<NavigationOutcome, String> {
    let page_id = ctx.new_page();
    let deadline = Instant::now() + Duration::from_millis(max_timeout_ms.max(1));
    let mut attempt: u32 = 0;
    let mut ever_challenged = false;
    let mut last_challenge = false;
    loop {
        let mut cookie_parts: Vec<String> = ctx
            .cookies()
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        cookie_parts.extend(request_cookies.iter().map(|(k, v)| format!("{k}={v}")));
        let cookie_header = (!cookie_parts.is_empty()).then(|| cookie_parts.join("; "));

        let page = ctx
            .page_mut(page_id)
            .ok_or("page vanished mid-navigation")?;
        page.navigate_async(url, cookie_header.as_deref(), post_data)
            .await?;
        let set_cookies = parse_set_cookies(&page.response_headers);
        let challenge = looks_like_challenge(page.html(), page.status);
        // `page`'s (and transitively `ctx`'s) mutable borrow ends here (NLL) — its last use was
        // computing the two owned values above — so `ctx.set_cookie` below can re-borrow `ctx`.

        for (k, v) in set_cookies {
            ctx.set_cookie(k, v);
        }
        last_challenge = challenge;
        if challenge {
            ever_challenged = true;
            metrics.challenges_detected_total.inc();
        }

        if !challenge || Instant::now() >= deadline {
            break;
        }

        let js_cookies = try_solve_via_js_engine(&ctx.config.stealth, url).await;
        if !js_cookies.is_empty() {
            metrics
                .js_engine_cookie_captures_total
                .inc_by(js_cookies.len() as u64);
        }
        for (k, v) in js_cookies {
            ctx.set_cookie(k, v);
        }

        attempt += 1;
        let backoff = Duration::from_millis(500 * attempt.min(6) as u64);
        if Instant::now() + backoff >= deadline {
            break;
        }
        tokio::time::sleep(backoff).await;
    }
    if last_challenge {
        return Err("Challenge remains unresolved within maxTimeout.".to_string());
    }
    let page = ctx.page(page_id).ok_or("page vanished after navigation")?;
    if page.status >= 400 {
        return Err(format!("Target returned HTTP {}.", page.status));
    }
    if ever_challenged {
        metrics.challenges_solved_total.inc();
    }
    Ok(NavigationOutcome {
        page_id,
        challenge_solved: ever_challenged,
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// §6. HANDLERS
// ─────────────────────────────────────────────────────────────────────────────

async fn handle_request(state: AppState, req: FlareRequest, start: i64) -> Response {
    if req.return_screenshot {
        return error_response(
            "returnScreenshot is not supported: this engine has no rendering/compositing \
             pipeline to produce a screenshot from",
            start,
        );
    }
    let Some(url) = req.url.clone() else {
        return error_response("Request parameter 'url' is mandatory.", start);
    };

    let (page_result, ephemeral_ctx) = if let Some(session_id) = req.session.clone() {
        let mut guard = state.store.0.lock().await;
        if !guard.contains_key(&session_id) {
            let Some(ttl_min) = req.session_ttl_minutes else {
                return error_response(format!("Session {session_id} doesn't exist."), start);
            };
            let ctx = new_context(session_id.clone(), req.proxy_url.clone());
            guard.insert(
                session_id.clone(),
                SessionEntry {
                    ctx: Arc::new(Mutex::new(ctx)),
                    last_used: Instant::now(),
                    ttl: Some(Duration::from_secs(ttl_min * 60)),
                },
            ); // LOOP-EXEMPT: see import above
            state.metrics.sessions_active.set(guard.len() as i64);
        }
        let entry = guard.get_mut(&session_id).expect("just ensured present");
        entry.last_used = Instant::now();
        let session_ctx = entry.ctx.clone();
        // The map guard is dropped here — before the navigation's `.await` — so other sessions
        // are not blocked by this one. The per-session mutex still serializes this session's own
        // requests, and `session_ctx` keeps the entry alive across the navigation even if the
        // session is destroyed concurrently (the destroy then drops only its own `Arc`).
        drop(guard);
        let result = {
            let mut ctx = session_ctx.lock().await;
            navigate_with_retry(
                &mut ctx,
                &url,
                req.post_data.as_deref(),
                &req.request_cookies,
                req.max_timeout_ms,
                &state.metrics,
            )
            .await
        };
        (result, None)
    } else {
        let mut ctx = new_context(uuid::Uuid::new_v4().to_string(), req.proxy_url.clone());
        let result = navigate_with_retry(
            &mut ctx,
            &url,
            req.post_data.as_deref(),
            &req.request_cookies,
            req.max_timeout_ms,
            &state.metrics,
        )
        .await;
        (result, Some(ctx))
    };

    let outcome = match page_result {
        Ok(outcome) => outcome,
        Err(e) => return error_response(format!("Navigation failed: {e}"), start),
    };
    let page_id = outcome.page_id;
    let message = if outcome.challenge_solved {
        "Challenge solved!"
    } else {
        "Navigation completed."
    };

    let host = host_of(&url);
    let secure = url.starts_with("https://");

    // Re-borrow through whichever context actually holds the page (session vs ephemeral).
    let build = |ctx: &BrowserContext| -> Response {
        let page = ctx.page(page_id).expect("just navigated");
        let cookies: Vec<Json> = ctx
            .cookies()
            .iter()
            .map(|(k, v)| cookie_json(k, v, &host, secure))
            .collect();
        let body = if req.return_only_cookies {
            String::new()
        } else {
            page.html().to_string()
        };
        let headers_json: Vec<(String, Json)> = page
            .response_headers
            .iter()
            .map(|(k, v)| (k.clone(), str_v(v.as_str())))
            .collect();
        json_response(
            StatusCode::OK,
            Json::Bu(vec![
                ("status".into(), str_v("ok")),
                ("message".into(), str_v(message)),
                (
                    "solution".into(),
                    Json::Bu(vec![
                        ("url".into(), str_v(page.url())),
                        ("status".into(), num_v(page.status as i64)),
                        ("headers".into(), Json::Bu(headers_json)),
                        ("response".into(), str_v(body)),
                        ("cookies".into(), Json::Fourth(cookies)),
                        ("userAgent".into(), str_v(effective_user_agent(ctx))),
                    ]),
                ),
                ("startTimestamp".into(), num_v(start)),
                ("endTimestamp".into(), num_v(now_ms())),
                ("version".into(), str_v(VERSION)),
            ]),
        )
    };

    match (&ephemeral_ctx, &req.session) {
        (Some(ctx), _) => build(ctx),
        (None, Some(session_id)) => {
            let session_ctx = {
                let guard = state.store.0.lock().await;
                guard
                    .get(session_id)
                    .expect("session existed above")
                    .ctx
                    .clone()
            };
            let ctx = session_ctx.lock().await;
            build(&ctx)
        }
        (None, None) => unreachable!("either session or ephemeral_ctx is always set"),
    }
}

async fn handle_sessions_create(state: AppState, req: FlareRequest, start: i64) -> Response {
    let id = req
        .session
        .clone()
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let ctx = new_context(id.clone(), req.proxy_url.clone());
    {
        let mut guard = state.store.0.lock().await;
        guard.insert(
            id.clone(),
            SessionEntry {
                ctx: Arc::new(Mutex::new(ctx)),
                last_used: Instant::now(),
                ttl: None,
            },
        ); // LOOP-EXEMPT: see import above
        state.metrics.sessions_active.set(guard.len() as i64);
    }
    json_response(
        StatusCode::OK,
        Json::Bu(vec![
            ("status".into(), str_v("ok")),
            ("message".into(), str_v("Session created successfully.")),
            ("session".into(), str_v(id)),
            ("startTimestamp".into(), num_v(start)),
            ("endTimestamp".into(), num_v(now_ms())),
            ("version".into(), str_v(VERSION)),
        ]),
    )
}

async fn handle_sessions_list(state: AppState, start: i64) -> Response {
    let guard = state.store.0.lock().await;
    let sessions: Vec<Json> = guard.keys().map(|k| str_v(k.clone())).collect();
    drop(guard);
    json_response(
        StatusCode::OK,
        Json::Bu(vec![
            ("status".into(), str_v("ok")),
            ("message".into(), str_v("")),
            ("sessions".into(), Json::Fourth(sessions)),
            ("startTimestamp".into(), num_v(start)),
            ("endTimestamp".into(), num_v(now_ms())),
            ("version".into(), str_v(VERSION)),
        ]),
    )
}

async fn handle_sessions_destroy(state: AppState, req: FlareRequest, start: i64) -> Response {
    let Some(id) = req.session.clone() else {
        return error_response("Request parameter 'session' is mandatory.", start);
    };
    let existed = {
        let mut guard = state.store.0.lock().await;
        let existed = guard.remove(&id).is_some();
        state.metrics.sessions_active.set(guard.len() as i64);
        existed
    };
    if !existed {
        return error_response(format!("Session {id} doesn't exist."), start);
    }
    json_response(
        StatusCode::OK,
        Json::Bu(vec![
            ("status".into(), str_v("ok")),
            ("message".into(), str_v("The session has been removed.")),
            ("startTimestamp".into(), num_v(start)),
            ("endTimestamp".into(), num_v(now_ms())),
            ("version".into(), str_v(VERSION)),
        ]),
    )
}

async fn handle_v1(state: AppState, req: Request) -> Response {
    let start = now_ms();
    state.metrics.requests_total.inc();
    let parsed = match parse_request(req.body()) {
        Ok(p) => p,
        Err(e) => return error_response(format!("invalid request: {e}"), start),
    };
    match parsed.cmd.as_str() {
        "request.get" | "request.post" => handle_request(state, parsed, start).await,
        "sessions.create" => handle_sessions_create(state, parsed, start).await,
        "sessions.list" => handle_sessions_list(state, start).await,
        "sessions.destroy" => handle_sessions_destroy(state, parsed, start).await,
        other => error_response(format!("Unknown cmd: {other}"), start),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §7. STARTUP SELF-CHECK — opt-in via TEST_URL. Upstream FlareSolverr defaults this to
//     https://www.google.com and always runs it; that means phoning out to a third party on
//     every process start by default, which this deployment doesn't do unless TEST_URL is set.
// ─────────────────────────────────────────────────────────────────────────────

async fn startup_self_check() {
    let Ok(test_url) = std::env::var("TEST_URL") else {
        return;
    };
    let mut ctx = new_context("startup-check", None);
    let page_id = ctx.new_page();
    let Some(page) = ctx.page_mut(page_id) else {
        return;
    };
    match page.navigate_async(&test_url, None, None).await {
        Ok(_) => eprintln!(
            "flaresolverr: startup check reached {test_url} (status {})",
            page.status
        ),
        Err(e) => eprintln!("flaresolverr: startup check could not reach {test_url}: {e}"),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §8. MAIN
// ─────────────────────────────────────────────────────────────────────────────

fn main() {
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8191);
    let host = listener_host(std::env::var("HOST").ok());
    let addr = format!("{host}:{port}");

    let prometheus_enabled = std::env::var("PROMETHEUS_ENABLED")
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false);
    let prometheus_port: u16 = std::env::var("PROMETHEUS_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8192);

    let registry = Registry::new();
    let metrics = Metrics::new(&registry);
    let store = SessionStore::new();
    let state = AppState {
        store: store.clone(),
        metrics: metrics.clone(),
    };

    let router = Router::new()
        .post("/v1", move |req| {
            let state = state.clone();
            async move { handle_v1(state, req).await }
        })
        .route_sync(Method::GET, "/health", |_req| Response::ok("OK"));

    eprintln!("flaresolverr (webfold native engine) listening on http://{addr}/v1");

    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    rt.block_on(startup_self_check());
    store.spawn_reaper(rt.handle(), metrics.sessions_active.clone());

    if prometheus_enabled {
        let metrics_addr = format!("{host}:{prometheus_port}");
        let metrics_router = Router::new().route_sync(Method::GET, "/metrics", registry.handler());
        eprintln!("flaresolverr: metrics on http://{metrics_addr}/metrics");
        rt.spawn(async move {
            if let Err(e) = webfold::router::serve(&metrics_addr, metrics_router).await {
                eprintln!("flaresolverr: metrics server error: {e}");
            }
        });
    }

    if let Err(e) = rt.block_on(webfold::router::serve(&addr, router)) {
        eprintln!("server error: {e}");
        std::process::exit(1);
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §9. TESTS
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn test_metrics() -> Metrics {
        Metrics::new(&Registry::new())
    }

    #[test]
    fn listener_defaults_to_loopback_and_preserves_explicit_host() {
        assert_eq!(listener_host(None), "127.0.0.1");
        assert_eq!(listener_host(Some("0.0.0.0".into())), "0.0.0.0");
        assert_eq!(listener_host(Some("192.0.2.10".into())), "192.0.2.10");
    }

    async fn target_server(
        final_status: Option<u16>,
        status: u16,
        body: &'static str,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut requests = 0;
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                requests += 1;
                let clean = final_status.is_some() && requests > 2;
                let (status, body) = if clean {
                    (final_status.unwrap(), "<p>Clean target body</p>")
                } else {
                    (status, body)
                };
                // the request head arrives in several writes
                let mut request = Vec::new();
                let mut chunk = [0u8; 4096];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = socket.read(&mut chunk).await.unwrap();
                    assert!(n > 0, "the client closed before finishing its request");
                    request.extend_from_slice(&chunk[..n]);
                }
                let response = format!("HTTP/1.1 {status} Target\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        (format!("http://{addr}/"), server)
    }

    async fn invoke_request(url: &str, session: bool, timeout: u64) -> (Json, Metrics) {
        let state = AppState {
            store: SessionStore::new(),
            metrics: test_metrics(),
        };
        let request = Json::Bu(vec![
            ("cmd".into(), str_v("request.get")),
            ("url".into(), str_v(url)),
            ("maxTimeout".into(), num_v(timeout as i64)),
            ("session".into(), str_v("fixture-session")),
            ("session_ttl_minutes".into(), num_v(1)),
        ]);
        let mut request = request;
        if !session {
            if let Json::Bu(fields) = &mut request {
                fields.retain(|(key, _)| key != "session");
            }
        }
        let request = Request::new(Method::POST, "/v1".parse().unwrap())
            .with_body(render_surface(&request, Surface::Json).into_bytes());
        let response =
            tokio::time::timeout(Duration::from_secs(10), handle_v1(state.clone(), request))
                .await
                .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.bytes().await;
        let json = parse_surface(Surface::Json, std::str::from_utf8(&bytes).unwrap()).unwrap();
        (json, state.metrics)
    }

    #[tokio::test]
    async fn unresolved_challenge_is_error_for_ephemeral_and_session_requests() {
        let (url, server) = target_server(None, 503, "<title>Just a moment...</title>").await;
        for session in [false, true] {
            let (json, metrics) = invoke_request(&url, session, 20).await;
            assert_eq!(obj_get(&json, "status").and_then(as_str), Some("error"));
            assert!(obj_get(&json, "message")
                .and_then(as_str)
                .unwrap()
                .contains("unresolved"));
            assert!(obj_get(&json, "solution").is_none());
            assert_eq!(metrics.challenges_solved_total.get(), 0);
        }
        server.abort();
    }

    #[tokio::test]
    async fn ordinary_http_errors_are_not_solved_challenges() {
        for status in [403, 500] {
            let (url, server) = target_server(None, status, "<p>Ordinary target error</p>").await;
            let (json, metrics) = invoke_request(&url, false, 20).await;
            assert_eq!(obj_get(&json, "status").and_then(as_str), Some("error"));
            assert!(obj_get(&json, "message")
                .and_then(as_str)
                .unwrap()
                .contains(&format!("HTTP {status}")));
            assert_eq!(metrics.challenges_solved_total.get(), 0);
            server.abort();
        }
    }

    #[tokio::test]
    async fn clean_navigation_has_a_truthful_message_and_full_solution() {
        let (url, server) = target_server(None, 200, "<p>Clean target body</p>").await;
        let (json, metrics) = invoke_request(&url, false, 20).await;
        assert_eq!(obj_get(&json, "status").and_then(as_str), Some("ok"));
        assert_eq!(
            obj_get(&json, "message").and_then(as_str),
            Some("Navigation completed.")
        );
        let solution = obj_get(&json, "solution").unwrap();
        assert_eq!(obj_get(solution, "status").and_then(as_u64), Some(200));
        assert!(obj_get(solution, "response")
            .and_then(as_str)
            .unwrap()
            .contains("Clean target body"));
        assert_eq!(metrics.challenges_solved_total.get(), 0);
        server.abort();
    }

    #[tokio::test]
    async fn challenge_then_clean_is_a_solved_transition() {
        let (url, server) = target_server(Some(200), 503, "<title>Just a moment...</title>").await;
        let (json, metrics) = invoke_request(&url, false, 3000).await;
        assert_eq!(obj_get(&json, "status").and_then(as_str), Some("ok"));
        assert_eq!(
            obj_get(&json, "message").and_then(as_str),
            Some("Challenge solved!")
        );
        assert_eq!(metrics.challenges_solved_total.get(), 1);
        server.abort();
    }

    #[tokio::test]
    async fn challenge_then_http_error_does_not_increment_solved_metric() {
        let (url, server) = target_server(Some(403), 503, "<title>Just a moment...</title>").await;
        let (json, metrics) = invoke_request(&url, false, 3000).await;
        assert_eq!(obj_get(&json, "status").and_then(as_str), Some("error"));
        assert_eq!(metrics.challenges_solved_total.get(), 0);
        server.abort();
    }

    /// APP-FLARE-03: the global session map lock must not be held across a navigation await.
    /// The first session is parked on a server that never answers; a second, distinct session
    /// must complete while the first is still in flight.
    #[tokio::test]
    async fn a_slow_session_navigation_does_not_block_another_session() {
        use std::sync::atomic::AtomicUsize;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let hang_addr = listener.local_addr().unwrap();
        let accepted = Arc::new(AtomicUsize::new(0));
        let seen = accepted.clone();
        let hanging = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                seen.fetch_add(1, Ordering::SeqCst);
                held.push(socket); // accepted, never answered
            }
        });
        let (fast_url, fast_server) = target_server(None, 200, "<p>Fast target body</p>").await;

        let state = AppState {
            store: SessionStore::new(),
            metrics: test_metrics(),
        };
        let v1 = |url: &str, session: &str, timeout: u64| {
            let body = render_surface(
                &Json::Bu(vec![
                    ("cmd".into(), str_v("request.get")),
                    ("url".into(), str_v(url)),
                    ("maxTimeout".into(), num_v(timeout as i64)),
                    ("session".into(), str_v(session)),
                    ("session_ttl_minutes".into(), num_v(1)),
                ]),
                Surface::Json,
            )
            .into_bytes();
            Request::new(Method::POST, "/v1".parse().unwrap()).with_body(body)
        };

        let first = tokio::spawn(handle_v1(
            state.clone(),
            v1(&format!("http://{hang_addr}/"), "session-a", 4000),
        ));
        // Wait for the first navigation to reach the network: it has passed the store lock.
        for _ in 0..200 {
            if accepted.load(Ordering::SeqCst) > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            accepted.load(Ordering::SeqCst) > 0,
            "the first session never reached its target, so the fixture proves nothing"
        );

        // Generous bound (4 s) against a completed loopback navigation that takes milliseconds,
        // and strictly below session-b's own `maxTimeout` so a timeout here is attributable to
        // the lock and not to B's navigation deadline.
        let second = tokio::time::timeout(
            Duration::from_millis(4000),
            handle_v1(state.clone(), v1(&fast_url, "session-b", 8000)),
        )
        .await
        .expect("second session blocked behind the first session's navigation lock");
        let json = parse_surface(
            Surface::Json,
            std::str::from_utf8(&second.bytes().await).unwrap(),
        )
        .unwrap();
        assert_eq!(
            obj_get(&json, "status").and_then(as_str),
            Some("ok"),
            "second session did not complete: {json:?}"
        );

        first.abort();
        hanging.abort();
        fast_server.abort();
    }

    /// Layer 1, proven end to end: a loopback server plays a Cloudflare-IUAM-shaped challenge
    /// page (503, "Just a moment...", an inline script that sets `document.cookie`).
    /// `navigate_with_retry` must run that script through the real engine and land the cookie in
    /// the session's jar — not just detect the challenge and give up.
    #[tokio::test]
    async fn js_engine_captures_a_cookie_set_by_a_challenge_script() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut buf = [0u8; 1024];
                    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                        match socket.read(&mut buf).await {
                            Ok(n) if n > 0 => request.extend_from_slice(&buf[..n]),
                            _ => break,
                        }
                    }
                    let body = r#"<html><head><title>Just a moment...</title></head><body>
<script>document.cookie = "cf_clearance=proof123; path=/";</script>
</body></html>"#;
                    let resp = format!(
                        "HTTP/1.1 503 Service Unavailable\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                });
            }
        });

        let mut ctx = new_context("test", None);
        let url = format!("http://{addr}/");
        // Short timeout: the fake server always answers with a challenge, so the retry loop
        // will run out the clock regardless — what's under test is whether layer 1 (real script
        // execution) captured the cookie along the way, not whether the loop "succeeds".
        let timeout_ms = if cfg!(debug_assertions) { 3000 } else { 1500 };
        let _ = navigate_with_retry(&mut ctx, &url, None, &[], timeout_ms, &test_metrics()).await;
        server.abort();

        let cookies: Vec<(String, String)> = ctx
            .cookies()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        assert!(
            cookies
                .iter()
                .any(|(k, v)| k == "cf_clearance" && v == "proof123"),
            "expected cf_clearance captured via real JS engine execution, got: {cookies:?}"
        );
    }

    #[test]
    fn looks_like_challenge_matches_known_markers() {
        assert!(looks_like_challenge("<title>Just a moment...</title>", 503));
        assert!(looks_like_challenge("ddos-guard protection", 403));
        assert!(!looks_like_challenge(
            "<title>Just a moment...</title>",
            200
        ));
        assert!(!looks_like_challenge("<h1>hello</h1>", 503));
    }

    #[test]
    fn parse_set_cookies_extracts_name_value_pairs() {
        let headers = vec![
            (
                "set-cookie".to_string(),
                "cf_clearance=abc123; path=/; secure".to_string(),
            ),
            ("content-type".to_string(), "text/html".to_string()),
        ];
        let cookies = parse_set_cookies(&headers);
        assert_eq!(
            cookies,
            vec![("cf_clearance".to_string(), "abc123".to_string())]
        );
    }
}
