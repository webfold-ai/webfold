//! webfold CDP server — a **compatible subset** of the Chrome DevTools Protocol over a
//! WebSocket endpoint. It speaks enough CDP to drive Playwright and Puppeteer through the paths
//! listed below; it is NOT a full browser protocol and there is no V8 behind it: page script
//! runs on webfold's own lifted-JS engine (`src/engine.rs`).
//!
//! The capability authority is the `match` in `dispatch.rs`. Every method falls into exactly one
//! class, and the class is queryable at runtime (`webfold.getCapabilities`, `webfold headless
//! capabilities`) and measured per client in `docs/CDP-CONFORMANCE.md`:
//!
//!   implemented — has an effect or returns data from the engine.
//!   no-op       — on the named allowlist in `caps.rs`; accepted with `{}`/a constant, no effect.
//!   unsupported — everything else, including methods that were never heard of: JSON-RPC
//!                 `-32601` "method not found". There is no silent-success catch-all.
//!
//! `Page.captureScreenshot` is webfold's own render pipeline (layout → paint ops → rasterize →
//! PNG/JPEG via `transcode`), not a desktop capture; see `page_capture_screenshot` for its
//! fidelity limit (no images/gradients/border-radius, inherited from `PaintOp`).
//!
//! apeiron faces:
//!   NB (Set)    = enabled domains, blocked origins
//!   B  (Map)    = session id → Session, target id → Page
//!   Event log (buffer)           = events, console messages, network log
//!   4th (Graph) = frame tree / page adjacency

use crate::engine::Engine;
use crate::substrate::Value as SgValue;
use crate::syscall::url_to_origin as origin_for_url;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::sync::Mutex;
use tokio::sync::Semaphore;
use tokio::time::{timeout, Duration};
use tokio_tungstenite::tungstenite::Message;

mod caps;
mod cookies;
mod debugger;
mod dispatch;
mod dom;
mod domains;
mod emulation;
mod hub;
pub(crate) use hub::{Heard, Hub};
mod extras;
mod frames;
mod held;
mod http;
mod input;
mod interaction;
mod local_browser;
pub use interaction::Interaction;
pub use local_browser::LocalBrowser;

/// Match the geometry used by CDP input, including its font fallback.
pub(crate) fn perception_rects(
    doc: &crate::dom::Document,
    viewport: (i64, i64),
) -> Vec<crate::layout::ElementRect> {
    dom::rich_layout(doc, viewport.0, viewport.1).0
}
pub use input::{
    click_default, parse_postback, plan_postback, plan_submission, postback_form, ClickDefault,
    Submission,
};

/// Resolve `href` against `base` with the URL rules the Input domain uses (the same function
/// the pw path calls). A shim: the `input` module stays private to `cdp`.
pub(crate) fn resolve_url(base: &str, href: &str) -> String {
    input::resolve_url(base, href)
}
mod inspect;
mod lifecycle;
#[cfg(feature = "secrets")]
mod live;
mod login;
mod network;
mod page;
mod pw;
pub use pw::Js;
pub use pw::{call_page_function, dispatch_in_world};
pub use pw::{clock_reads, forced_layouts, user_timeline};
pub(crate) use pw::{
    dispatch_window_in_world, resume_dispatch, run_page_script, same_document_traversal, WorldBox,
};
pub use pw::{
    eval_module_script, eval_script, parse_ms, script_coverage, set_coverage, unused_bytes,
};
pub use pw::{fire_queued_timers, listeners_on, ListenTarget};
pub(crate) use pw::{
    sw_registration_id, DomEv, IdbData, LiveNote, PauseInfo, PausedDecision, PendingMessage, SwReg,
};
pub use subrequest::{Credentials, Fetched, PageNet, PageNetCall, RedirectMode, SubReq};
pub(crate) use subrequest::{NetCtx, SubresourceCache};
mod runtime;
mod session;
mod subrequest;
mod target;
#[cfg(test)]
mod tests;

pub use caps::capabilities_json;
use cookies::*;
use dispatch::*;
use dom::*;
use emulation::*;
use input::*;
use inspect::*;
use lifecycle::*;
#[cfg(feature = "secrets")]
pub use login::{LoginCredential, LoginOpts};
use network::*;
use page::*;
/// The wall-clock budget of page script (`Engine::set_js_budget_ms`, `WEBFOLD_JS_BUDGET_MS`).
pub use pw::budget as js_budget;
use runtime::*;
use session::*;
use target::*;

#[derive(Deserialize)]
struct CdpRequest {
    id: Option<Value>,
    #[serde(default)]
    method: String,
    #[serde(default)]
    params: Value,
    #[serde(rename = "sessionId", default)]
    session_id: Option<String>,
}

// ─────────────────────────────────────────────────────────────────────────────
// SERVER
// ─────────────────────────────────────────────────────────────────────────────

/// Bind `addr` and serve CDP connections forever.
pub async fn serve(engine: Engine, addr: &str) -> Result<(), String> {
    serve_with_profile(engine, addr, None).await
}

/// A one-shot view of the committed, script-mutated document, using the same
/// CDP navigation and deferred-script dispatcher as an attached browser client.
/// `status` is the observed HTTP status, not a synthetic success code.
pub struct RenderedPage {
    pub html: String,
    pub markdown: String,
    pub title: String,
    pub final_url: String,
    pub status: u16,
}

/// Render one public HTTP(S) page in a fresh in-process browser context.
/// Give deferred scripts a bounded observation window; this is not a claim
/// that an arbitrary web application has finished loading. Do not fall back
/// to the unexecuted HTML or bypass an explicitly requested proxy.
pub async fn render_once(
    url: &str,
    stealth: bool,
    proxy: Option<&str>,
    wait_ms: u64,
    timeout_ms: u64,
) -> Result<RenderedPage, String> {
    if proxy.is_some_and(|p| !p.is_empty()) {
        return Err("native CDP proxyServer is unsupported; refusing direct navigation".into());
    }
    if wait_ms > 10_000 || timeout_ms == 0 || timeout_ms > 600_000 || wait_ms >= timeout_ms {
        return Err("invalid headless observation window or timeout".into());
    }
    let parsed = url::Url::parse(url).map_err(|_| "invalid navigation URL")?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("headless navigation requires an HTTP(S) URL".into());
    }
    timeout(Duration::from_millis(timeout_ms), async {
        LivePage::open(url, stealth).await?.observe(wait_ms).await
    })
    .await
    .map_err(|_| "native headless navigation timed out".to_string())?
}

/// One isolated native target, retained across observations and input.
pub struct LivePage {
    session: Session,
    id: u64,
}

impl LivePage {
    /// The host must impose the same timeout and egress policy as for render_once.
    pub async fn open(url: &str, stealth: bool) -> Result<Self, String> {
        Self::open_with_profile(url, stealth, None).await
    }

    /// Local operators and tenant-bound sandbox workers may supply an exclusive profile.
    pub async fn open_with_profile(
        url: &str,
        stealth: bool,
        profile: Option<Arc<crate::profile::Profile>>,
    ) -> Result<Self, String> {
        let parsed = url::Url::parse(url).map_err(|_| "invalid navigation URL")?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err("expected HTTP(S) URL".into());
        }
        let mut engine = Engine::new();
        if stealth {
            let mut config = crate::stealth::StealthConfig::new();
            config.enable_all();
            engine = engine.with_stealth(config);
        }
        if let Some(p) = &profile {
            engine.seed_local_storage(p.local_storage());
            engine.seed_service_workers(p.service_workers());
        }
        engine.set_capture_downloads(true);
        engine.set_markdown_on_load(false);
        engine.set_defer_callbacks(true);
        let engine = Arc::new(Mutex::new(engine));
        let (tx, rx) = mpsc::unbounded_channel();
        // No external client consumes events; discard them rather than buffering.
        drop(rx);
        let mut session = Session::with_gate(engine.clone(), tx, Arc::new(Semaphore::new(1)));
        if profile.is_some() {
            session.attach_shared(session::SharedDefault::new(profile));
        }
        let target = dispatch(
            &mut session,
            "Target.createTarget",
            json!({"url":"about:blank"}),
        )
        .await
        .map_err(|(_, m)| m)?;
        let id = target["targetId"]
            .as_str()
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or("native CDP target creation failed")?;
        let navigation = dispatch(&mut session, "Page.navigate", json!({"url":url}))
            .await
            .map_err(|(_, m)| m)?;
        if let Some(error) = navigation["errorText"].as_str() {
            return Err(error.to_string());
        }
        if navigation["responseCode"].as_u64().is_none()
            || navigation["isDownload"].as_bool() == Some(true)
        {
            return Err("navigation did not commit an HTTP document".into());
        }
        Ok(Self { session, id })
    }

    /// Force an acknowledged snapshot on a single-owner hosted target. Background
    /// CDP flushes can log and continue, but a durable operation must report I/O errors.
    pub async fn checkpoint_profile(&mut self) -> Result<(), String> {
        let shared = self.session.shared.as_ref().ok_or("no shared context")?;
        let profile = shared.profile.as_ref().ok_or("no profile")?;
        let cookies = self
            .session
            .contexts
            .get("default")
            .ok_or("missing context")?
            .cookies
            .all()
            .iter()
            .map(cookies::Cookie::to_json)
            .collect();
        let (workers, storage) = {
            let engine = self.session.engine.lock().await;
            (
                engine.service_worker_snapshot(),
                engine.local_storage_snapshot(),
            )
        };
        profile.store_service_workers(workers)?;
        profile.store_state(cookies, storage)
    }

    /// Snapshot the current engine document without another navigation.
    pub async fn document(&self) -> Result<crate::dom::Document, String> {
        self.session
            .engine
            .lock()
            .await
            .page_document(self.id)
            .cloned()
            .ok_or_else(|| "no live document".to_owned())
    }

    /// Audit the exact DOM used for the last observation, including script mutations.
    pub async fn accessibility(&self) -> Result<Value, String> {
        let doc = self.document().await?;
        let sheet = crate::css::collect_stylesheet(&doc);
        let findings = crate::a11y::audit_all(
            &doc,
            &sheet,
            crate::a11y::ViewportParams::new(DEFAULT_VIEWPORT_W, DEFAULT_VIEWPORT_H),
        );
        let mut counts = std::collections::BTreeMap::new();
        for finding in &findings {
            *counts.entry(finding.rule).or_insert(0usize) += 1;
        }
        Ok(
            json!({"rules":crate::a11y::rule_catalog().len(),"findings":findings.len(),"by_rule":counts}),
        )
    }

    /// Dispatch a primary button click in viewport coordinates.
    pub async fn click(&mut self, x: u16, y: u16) -> Result<(), String> {
        for (kind, buttons) in [("mousePressed", 1), ("mouseReleased", 0)] {
            dispatch(
                &mut self.session,
                "Input.dispatchMouseEvent",
                json!({"type":kind,"x":x,"y":y,"button":"left","buttons":buttons,"clickCount":1}),
            )
            .await
            .map_err(|(_, message)| message)?;
        }
        Ok(())
    }

    /// Read the same live target after bounded event processing.
    pub async fn observe(&mut self, wait_ms: u64) -> Result<RenderedPage, String> {
        if wait_ms > 10_000 {
            return Err("invalid observation window".into());
        }
        let id = self.id;
        let engine = self.session.engine.clone();
        // Drive the very same deferred script/timer/microtask path used on the
        // next CDP call, including the network context and pending navigations.
        let until = tokio::time::Instant::now() + Duration::from_millis(wait_ms);
        loop {
            self.pump().await;
            let remaining = until.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            tokio::time::sleep(remaining.min(Duration::from_millis(50))).await;
        }
        let rendered = dispatch(&mut self.session, "DOM.getOuterHTML", json!({}))
            .await
            .map_err(|(_, m)| m)?;
        let html = rendered["outerHTML"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("native CDP returned no committed DOM")?;
        self.session.push_shared().await;
        let engine = engine.lock().await;
        let final_url = engine
            .page_url(id)
            .ok_or("missing committed URL")?
            .to_string();
        let status = engine
            .page_status(id)
            .filter(|s| *s > 0)
            .ok_or("missing HTTP status")?;
        let title = engine.query(id, "title").unwrap_or_default();
        let blocks = crate::html_extract::to_blocks(html, &final_url);
        let (markdown, _, _) = crate::html_extract::render(&blocks, None, 1);
        Ok(RenderedPage {
            html: html.to_owned(),
            markdown,
            title,
            final_url,
            status,
        })
    }
}

/// [`serve`] with the default browser context of every connection backed by `profile`: cookies
/// from earlier runs are there when a client connects, and what a login sets survives the process.
pub async fn serve_with_profile(
    engine: Engine,
    addr: &str,
    profile: Option<Arc<crate::profile::Profile>>,
) -> Result<(), String> {
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| format!("cdp bind {addr}: {e}"))?;
    eprintln!("webfold CDP server on ws://{addr}");
    serve_listener_with_profile(engine, listener, profile).await;
    Ok(())
}

/// Serve CDP connections on an already-bound listener (lets an embedder or a test bind port 0
/// and read the address back). Never returns while the listener is healthy.
pub async fn serve_listener(engine: Engine, listener: TcpListener) {
    serve_listener_with_profile(engine, listener, None).await;
}

/// [`serve_listener`] with a persistent profile (see [`serve_with_profile`]).
pub async fn serve_listener_with_profile(
    mut engine: Engine,
    listener: TcpListener,
    profile: Option<Arc<crate::profile::Profile>>,
) {
    // The CDP server captures downloads instead of rendering attachments (`domains.rs`), on
    // the engine it owns only.
    engine.set_capture_downloads(true);
    // Clients read the DOM; the Markdown a navigation could also return is never used here.
    engine.set_markdown_on_load(false);
    // Listener and timer callbacks run in the interpreter, which sees the whole script language the lifter does not.
    engine.set_defer_callbacks(true);
    // Like a browser that has just started, the server has a tab open; chromedriver and the like look for one.
    if engine.page_ids().is_empty() {
        engine.new_page("about:blank");
    }
    accept_loop(
        listener,
        Arc::new(Mutex::new(engine)),
        Arc::new(Semaphore::new(8)),
        profile,
    )
    .await;
}

async fn accept_loop(
    listener: TcpListener,
    engine: Arc<Mutex<Engine>>,
    navigation_gate: Arc<Semaphore>,
    profile: Option<Arc<crate::profile::Profile>>,
) {
    // One default context for every connection, as in Chrome; persisted when there is a profile.
    if let Some(p) = &profile {
        let mut e = engine.lock().await;
        e.seed_local_storage(p.local_storage());
        e.seed_service_workers(p.service_workers());
    }
    let shared = session::SharedDefault::new(profile);
    // The id in `/devtools/browser/<id>`, stable for the life of the server.
    let browser_id = format!(
        "{:016x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0) as u64
            ^ std::process::id() as u64
    );
    loop {
        match listener.accept().await {
            Ok((mut stream, _)) => {
                // CDP replies are small frames; with Nagle on, each waits for the client's delayed ACK (about 40 ms)
                let _ = stream.set_nodelay(true);
                let engine = engine.clone();
                let navigation_gate = navigation_gate.clone();
                let shared = shared.clone();
                let browser_id = browser_id.clone();
                tokio::spawn(async move {
                    let page = match http::route(&mut stream, &engine, &browser_id).await {
                        http::Route::WebSocket { page } => page,
                        http::Route::Answered | http::Route::Drop => return,
                    };
                    match hub::start(stream).await {
                        Some(hub) => {
                            let (event_tx, event_rx) = mpsc::unbounded_channel();
                            let mut session = Session::with_gate(engine, event_tx, navigation_gate);
                            session.attach_shared(shared);
                            if let Some(id) = page {
                                // A connection to `/devtools/page/<id>` speaks to that one page, with no sessionId.
                                session.targets.insert(
                                    id,
                                    target::TargetMeta {
                                        context: "default".into(),
                                        ..Default::default()
                                    },
                                );
                                session.target_context.insert(id, "default".into());
                                session.target_id = Some(id.to_string());
                            }
                            message_loop(hub, session, event_rx).await;
                        }
                        None => {}
                    }
                });
            }
            Err(e) => {
                eprintln!("cdp accept: {e}");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
}

/// One connection's read/respond loop. This is an iterative `loop`: a recursive
/// `message_loop(..).await` nests one future per message and overflows the worker stack after a
/// few dozen messages (measured on a82bef8, see docs/CDP-CONFORMANCE.md).
async fn message_loop(
    hub: Arc<hub::Hub>,
    mut session: Session,
    mut event_rx: mpsc::UnboundedReceiver<Value>,
) {
    loop {
        // the interpreter may stop at a breakpoint while handling a message: it listens on the hub itself then
        session.engine.lock().await.set_pause_hub(Some(hub.clone()));
        tokio::select! {
            biased;
            msg = hub.recv() => {
                let text = match msg {
                    Some(Message::Text(t)) => t.to_string(),
                    Some(Message::Binary(b)) => match String::from_utf8(b.to_vec()) {
                        Ok(s) => s,
                        Err(_) => continue,
                    },
                    Some(Message::Ping(_) | Message::Pong(_) | Message::Frame(_)) => continue,
                    Some(Message::Close(_)) | None => return,
                };
                trace('<', &text);
                session.pull_shared();
                let resp = handle_message(&mut session, &text).await;
                let closing = session.closing;
                // Chrome emits events (targetCreated, attachedToTarget) BEFORE the
                // triggering command's response. Drain them first so a flatten-mode
                // client (Playwright) registers the page before createTarget resolves.
                while let Ok(ev) = event_rx.try_recv() {
                    send_json(&hub, &ev);
                }
                if let Some(resp) = resp {
                    send_json(&hub, &resp);
                }
                session.push_shared().await;
                // A navigation the command's script asked for (a submitted form, a `javascript:` link) is performed
                // now, after its response, as Chrome does: the client sees the response before the document changes.
                if let Some(id) = session.target_id.as_deref().and_then(|t| t.parse::<u64>().ok()) {
                    // Location changes requested from JS run after dispatch released
                    // its network slot. The next document needs its own network context.
                    if session.engine.lock().await.has_navigation_request(id) {
                        pw::glue::net_begin(&mut session,id).await;
                        pw::glue::run_pending_navigation(&mut session, id).await;
                        pw::glue::net_end(&mut session,id).await;
                        session.push_shared().await;
                    }
                }
                let ids: Vec<u64> = session.pages.keys().copied().collect();
                session.tick_wanted = session.engine.lock().await.any_ticking(&ids);
                if closing {
                    hub.send_message(Message::Close(None));
                    return;
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(20)), if session.tick_wanted => {
                // timers and events that come due while the client is idle (a `setTimeout` that raises a dialog)
                let ids: Vec<u64> = session.pages.keys().copied().collect();
                let saved = session.target_id.clone();
                for id in ids {
                    if session.engine.lock().await.any_ticking(&[id]) {
                        session.target_id = Some(id.to_string());
                        pw::glue::net_begin(&mut session,id).await;
                        lifecycle::flush_page_events(&mut session, id).await;
                        pw::glue::net_end(&mut session,id).await;
                    }
                }
                session.target_id = saved;
                while let Ok(ev) = event_rx.try_recv() {
                    send_json(&hub, &ev);
                }
                let ids: Vec<u64> = session.pages.keys().copied().collect();
                session.tick_wanted = session.engine.lock().await.any_ticking(&ids);
                session.push_shared().await;
            }
            _ = tokio::time::sleep(Duration::from_millis(10)), if !session.awaits.is_empty() => {
                for resp in pw::glue::poll_awaits(&mut session).await {
                    while let Ok(ev) = event_rx.try_recv() {
                        send_json(&hub, &ev);
                    }
                    send_json(&hub, &resp);
                }
                session.push_shared().await;
            }
            event = event_rx.recv() => {
                if let Some(ev) = event {
                    send_json(&hub, &ev);
                }
                // A deferred navigation finishes between messages; its Set-Cookie lands here.
                session.pull_shared();
                session.push_shared().await;
            }
        }
    }
}

/// `WEBFOLD_CDP_TRACE=<file>`: every message in (`<`) and out (`>`), one per line, for debugging a client.
fn trace(dir: char, text: &str) {
    use std::io::Write;
    if let Some(path) = std::env::var_os("WEBFOLD_CDP_TRACE") {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let limit = std::env::var("WEBFOLD_CDP_TRACE_MAX")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(1500);
            let cut: String = text.chars().take(limit).collect();
            let _ = writeln!(f, "{dir} {cut}");
        }
    }
}

fn send_json(hub: &hub::Hub, val: &Value) {
    hub.send(val);
}

async fn handle_message(session: &mut Session, text: &str) -> Option<Value> {
    let req: CdpRequest = match serde_json::from_str(text) {
        Ok(r) => r,
        Err(e) => return Some(error_resp(None, -32700, &format!("parse: {e}"))),
    };
    let has_id = req.id.is_some();
    let sid = req.session_id.clone();
    // Flatten mode: a command carrying a page `sessionId` addresses THAT page, whichever page
    // was addressed last.
    if let Some(t) = sid.as_deref().and_then(target_of_session_id) {
        if session.detached.contains(&t) && has_id {
            return Some(error_resp(
                req.id,
                -32001,
                "Session with given id not found.",
            ));
        }
        session.target_id = Some(t);
    }
    session.caller_session = sid.clone();
    if let Some(s) = sid
        .as_ref()
        .filter(|s| !s.contains("-x") && !s.starts_with("WFS-tab-"))
    {
        session.used_sessions.insert(s.clone());
    }
    session.via_tab = sid
        .as_deref()
        .filter(|s| s.starts_with("WFS-tab-"))
        .map(str::to_string);
    // The page the command addresses, for its `Performance` accounting: only a command sent on
    // a page session has one (`session.target_id` is whichever page was addressed last).
    let page = sid
        .as_deref()
        .and_then(target_of_session_id)
        .and_then(|t| t.parse::<u64>().ok());
    let started = std::time::Instant::now();
    let result = dispatch(session, &req.method, req.params).await;
    domains::account_command(
        session,
        page,
        &req.method,
        started.elapsed().as_micros() as u64,
    );
    if session.defer_response {
        // The handler paused (request interception): the answer is sent when the client
        // resolves it. Remember whom to answer.
        session.defer_response = false;
        if let Some(key) = session.last_paused.take() {
            if let Some(p) = session.paused.get_mut(&key) {
                p.reply = Some((req.id.clone().unwrap_or(Value::Null), sid.clone()));
            }
        }
        return None;
    }
    if let Some(mut parked) = session.defer_await.take() {
        // the awaited promise waits on the client: answer when it settles
        parked.reply = Some((req.id.clone().unwrap_or(Value::Null), sid.clone()));
        session.awaits.push(parked);
        return None;
    }
    if !has_id {
        return None;
    }
    Some(match result {
        Ok(v) => {
            let mut resp = json!({ "result": v });
            if let Some(id) = req.id {
                resp["id"] = id;
            }
            if let Some(s) = sid {
                resp["sessionId"] = json!(s);
            }
            resp
        }
        Err((code, msg)) => {
            let mut resp = error_resp(req.id, code, &msg);
            if let Some(s) = sid {
                resp["sessionId"] = json!(s);
            }
            resp
        }
    })
}

fn error_resp(id: Option<Value>, code: i64, message: &str) -> Value {
    let mut resp = json!({ "error": { "code": code, "message": message } });
    if let Some(id) = id {
        resp["id"] = id;
    } else {
        resp["id"] = Value::Null;
    }
    resp
}

/// A login stopped at a challenge: the credential, the engine and page it stopped on, and the default context's cookies
/// (which hold the half-finished session the server is waiting on).
#[cfg(feature = "secrets")]
struct PendingLogin {
    name: String,
    engine: Arc<Mutex<Engine>>,
    page: u64,
    shared: Arc<session::SharedDefault>,
}

#[cfg(feature = "secrets")]
static PENDING_LOGINS: std::sync::Mutex<Vec<PendingLogin>> = std::sync::Mutex::new(Vec::new());

/// Open profiles by directory: a profile is locked to one holder, so a long-lived process (the MCP server) opens each
/// once and every login reuses it.
static OPEN_PROFILES: std::sync::Mutex<Vec<(std::path::PathBuf, Arc<crate::profile::Profile>)>> =
    std::sync::Mutex::new(Vec::new());

pub fn open_profile(dir: &std::path::Path) -> Result<Arc<crate::profile::Profile>, String> {
    let mut all = OPEN_PROFILES
        .lock()
        .map_err(|_| "profile registry poisoned")?;
    if let Some((_, p)) = all.iter().find(|(d, _)| d == dir) {
        return Ok(p.clone());
    }
    let p = Arc::new(crate::profile::Profile::open(dir)?);
    all.push((dir.to_path_buf(), p.clone()));
    Ok(p)
}

/// Sign in with the kleis credential `login/<name>` in an in-process engine, no CDP client needed, and (with a
/// `profile_dir`) keep what the login set. Returns `{state, steps, url, evidence, detail?}`; never a secret.
///
/// A `challenge` result leaves the page and its cookies where they stopped. Calling again with the same `name` and a `code`
/// types that code into the challenge and continues; without a `code` the pending login is discarded and starts over.
#[cfg(feature = "secrets")]
pub async fn login_in_process(
    name: &str,
    url: Option<&str>,
    code: Option<&str>,
    profile_dir: Option<&std::path::Path>,
) -> Result<Value, String> {
    let pending = {
        let mut all = PENDING_LOGINS.lock().map_err(|_| "login state poisoned")?;
        let at = all.iter().position(|p| p.name == name);
        at.map(|i| all.remove(i))
    };
    let resumed = pending.filter(|_| code.is_some());
    if code.is_some() && resumed.is_none() {
        return Err(format!(
            "no login for `{name}` is waiting on a code in this process; call without a code first (a one-shot CLI process cannot resume)"
        ));
    }
    let (engine, shared, page_id) = match resumed {
        Some(p) => (p.engine, p.shared, Some(p.page)),
        None => {
            let profile = profile_dir.map(open_profile).transpose()?;
            let mut engine = Engine::new();
            if let Some(p) = &profile {
                engine.seed_local_storage(p.local_storage());
            }
            (
                Arc::new(Mutex::new(engine)),
                session::SharedDefault::new(profile),
                None,
            )
        }
    };
    let (tx, _rx) = mpsc::unbounded_channel();
    let mut session = Session::with_gate(engine.clone(), tx, Arc::new(Semaphore::new(1)));
    session.attach_shared(shared.clone());
    match page_id {
        Some(id) => {
            session.targets.insert(
                id,
                target::TargetMeta {
                    context: "default".into(),
                    ..Default::default()
                },
            );
            session.target_context.insert(id, "default".into());
            session.target_id = Some(id.to_string());
        }
        None => {
            dispatch::dispatch(
                &mut session,
                "Target.createTarget",
                json!({ "url": "about:blank" }),
            )
            .await
            .map_err(|(_, m)| m)?;
        }
    }
    let mut params = json!({ "credential": name });
    if let Some(u) = url {
        params["url"] = json!(u);
    }
    if let Some(c) = code {
        params["code"] = json!(c);
    }
    let out = dispatch::dispatch(&mut session, "webfold.login", params)
        .await
        .map_err(|(_, m)| m)?;
    session.push_shared().await;
    if out["state"] == "challenge" {
        if let Some(page) = session
            .target_id
            .as_deref()
            .and_then(|t| t.parse::<u64>().ok())
        {
            if let Ok(mut all) = PENDING_LOGINS.lock() {
                all.retain(|p| p.name != name);
                all.push(PendingLogin {
                    name: name.to_string(),
                    engine,
                    page,
                    shared,
                });
            }
        }
    }
    Ok(out)
}
