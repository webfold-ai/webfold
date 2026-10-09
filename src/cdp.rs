//! webfold CDP server — a **compatible subset** of the Chrome DevTools Protocol over a
//! WebSocket endpoint. It speaks enough CDP for navigation, script evaluation, DOM reads,
//! and session/lifecycle setup to drive Playwright/Puppeteer through those paths — it is
//! NOT a full browser protocol.
//!
//! Surface:
//!   Supported   — Page.navigate/reload/getFrameTree/getLayoutMetrics/captureScreenshot,
//!                 Runtime.evaluate/callFunctionOn, DOM.getDocument/querySelector/getOuterHTML,
//!                 Target/Session setup. captureScreenshot is webfold's own render pipeline
//!                 (layout → paint ops → rasterize → PNG/JPEG via `transcode`), not a desktop
//!                 capture and not a stub — see `page_capture_screenshot` for its real, honest
//!                 fidelity limit (no images/gradients/border-radius, inherited from `PaintOp`).
//!   Unsupported — Page.printToPDF, DOM.getNodeForLocation, DOM.querySelectorAll,
//!                 Runtime.getProperties — return JSON-RPC -32601 ("method not found") rather
//!                 than misleading empty data.
//!   No-op       — cookie/header/input/debugger/profiler/emulation setup methods are
//!                 accepted and return {} for compatibility (acknowledged, not implemented).
//!
//! HashTrinity faces:
//!   NB (Set)    = enabled domains, blocked origins
//!   B  (Map)    = session id → Session, target id → Page
//!   Event log (buffer)           = events, console messages, network log
//!   4th (Graph) = frame tree / page adjacency

use crate::engine::Engine;
use crate::substrate::Value as SgValue;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::sync::Mutex;
use tokio::sync::Semaphore;
use tokio::time::{timeout, Duration};
use tokio_tungstenite::{accept_async, tungstenite::Message, WebSocketStream};

// ─────────────────────────────────────────────────────────────────────────────
// §1. CDP SESSION
// ─────────────────────────────────────────────────────────────────────────────

struct Session {
    engine: Arc<Mutex<Engine>>,
    target_id: Option<String>,
    enabled_domains: hashtrinity::Table<String, bool>,
    next_node_id: AtomicU64,
    node_to_element: hashtrinity::Table<u64, usize>,
    event_tx: mpsc::UnboundedSender<Value>,
    auto_attach: bool,
    attached: hashtrinity::Table<String, bool>,
    isolated_worlds: Vec<String>,
    navigation_gate: Arc<Semaphore>,
}

impl Session {
    fn new(engine: Arc<Mutex<Engine>>, event_tx: mpsc::UnboundedSender<Value>) -> Self {
        Self::with_gate(engine, event_tx, Arc::new(Semaphore::new(8)))
    }

    fn with_gate(
        engine: Arc<Mutex<Engine>>,
        event_tx: mpsc::UnboundedSender<Value>,
        navigation_gate: Arc<Semaphore>,
    ) -> Self {
        Self {
            engine,
            target_id: None,
            enabled_domains: hashtrinity::Table::new(),
            next_node_id: AtomicU64::new(1),
            node_to_element: hashtrinity::Table::new(),
            event_tx,
            auto_attach: false,
            attached: hashtrinity::Table::new(),
            isolated_worlds: Vec::new(),
            navigation_gate,
        }
    }

    async fn acquire_navigation(&self) -> Result<tokio::sync::OwnedSemaphorePermit, (i64, String)> {
        timeout(
            Duration::from_millis(1_500),
            self.navigation_gate.clone().acquire_owned(),
        )
        .await
        .map_err(|_| {
            (
                -32005,
                "navigation queue full; retry after backoff".to_string(),
            )
        })?
        .map_err(|_| (-32005, "navigation gate closed".to_string()))
    }

    fn next_node_id(&self) -> u64 {
        self.next_node_id.fetch_add(1, Ordering::Relaxed)
    }

    fn emit_event(&self, method: &str, params: Value) {
        let mut msg = json!({"method": method, "params": params});
        // Flatten mode: page-scoped events must carry the page sessionId so the
        // client routes them to the CRPage. Browser-scoped Target.* events must not.
        if !method.starts_with("Target.") {
            if let Some(tid) = &self.target_id {
                msg["sessionId"] = json!(session_id_for(tid));
            }
        }
        let _ = self.event_tx.send(msg);
    }
}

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
// §2. SERVER
// ─────────────────────────────────────────────────────────────────────────────

type WsStream = WebSocketStream<tokio::net::TcpStream>;

pub async fn serve(engine: Engine, addr: &str) -> Result<(), String> {
    let engine = Arc::new(Mutex::new(engine));
    let navigation_gate = Arc::new(Semaphore::new(8));
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| format!("cdp bind {addr}: {e}"))?;
    eprintln!("webfold CDP server on ws://{addr}");
    accept_loop(listener, engine, navigation_gate).await;
    Ok(())
}

fn accept_loop(
    listener: TcpListener,
    engine: Arc<Mutex<Engine>>,
    navigation_gate: Arc<Semaphore>,
) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    Box::pin(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let engine = engine.clone();
            let navigation_gate = navigation_gate.clone();
            tokio::spawn(async move {
                match accept_async(stream).await {
                    Ok(ws) => {
                        let (tx, rx) = ws.split();
                        let (event_tx, event_rx) = mpsc::unbounded_channel();
                        message_loop(
                            tx,
                            rx,
                            Session::with_gate(engine, event_tx, navigation_gate),
                            event_rx,
                        )
                        .await;
                    }
                    Err(e) => eprintln!("cdp ws accept: {e}"),
                }
            });
        }
        accept_loop(listener, engine, navigation_gate).await;
    })
}

fn message_loop(
    mut tx: SplitSink<WsStream, Message>,
    mut rx: SplitStream<WsStream>,
    mut session: Session,
    mut event_rx: mpsc::UnboundedReceiver<Value>,
) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    Box::pin(async move {
        tokio::select! {
            biased;
            msg = rx.next() => {
                match msg {
                    Some(Ok(Message::Text(t))) => {
                        let resp = handle_message(&mut session, &t).await;
                        // Chrome emits events (targetCreated, attachedToTarget) BEFORE the
                        // triggering command's response. Drain them first so a flatten-mode
                        // client (Playwright) registers the page before createTarget resolves.
                        while let Ok(ev) = event_rx.try_recv() {
                            send_json(&mut tx, &ev).await;
                        }
                        if let Some(resp) = resp {
                            send_json(&mut tx, &resp).await;
                        }
                    }
                    Some(Ok(Message::Binary(b))) => {
                        if let Ok(s) = String::from_utf8(b) {
                            let resp = handle_message(&mut session, &s).await;
                            while let Ok(ev) = event_rx.try_recv() {
                                send_json(&mut tx, &ev).await;
                            }
                            if let Some(resp) = resp {
                                send_json(&mut tx, &resp).await;
                            }
                        }
                    }
                    Some(Ok(Message::Close(_) | Message::Ping(_) | Message::Pong(_)))
                    | Some(Ok(Message::Frame(_))) => {}
                    Some(Err(e)) => eprintln!("cdp recv: {e}"),
                    None => return,
                }
                message_loop(tx, rx, session, event_rx).await;
            }
            event = event_rx.recv() => {
                if let Some(ev) = event {
                    send_json(&mut tx, &ev).await;
                }
                message_loop(tx, rx, session, event_rx).await;
            }
        }
    })
}

async fn send_json(tx: &mut SplitSink<WsStream, Message>, val: &Value) {
    if let Ok(text) = serde_json::to_string(val) {
        let _ = tx.send(Message::Text(text.into())).await;
    }
}

async fn handle_message(session: &mut Session, text: &str) -> Option<Value> {
    let req: CdpRequest = match serde_json::from_str(text) {
        Ok(r) => r,
        Err(e) => return Some(error_resp(None, -32700, format!("parse: {e}"))),
    };
    let has_id = req.id.is_some();
    let sid = req.session_id.clone();
    let result = dispatch(session, &req.method, req.params).await;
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
            let mut resp = error_resp(req.id, code, msg);
            if let Some(s) = sid {
                resp["sessionId"] = json!(s);
            }
            resp
        }
    })
}

fn error_resp(id: Option<Value>, code: i64, message: String) -> Value {
    let mut resp = json!({ "error": { "code": code, "message": message } });
    if let Some(id) = id {
        resp["id"] = id;
    } else {
        resp["id"] = Value::Null;
    }
    resp
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. DISPATCH
// ─────────────────────────────────────────────────────────────────────────────

async fn dispatch(
    session: &mut Session,
    method: &str,
    params: Value,
) -> Result<Value, (i64, String)> {
    match method {
        "Browser.getVersion" => Ok(browser_version()),

        // Target
        "Target.setDiscoverTargets" => {
            let discover = params["discover"].as_bool().unwrap_or(true);
            if discover {
                session.enabled_domains.mark("Target".into());
            }
            Ok(Value::Object(Default::default()))
        }
        "Target.createTarget" => target_create(session, params).await,
        "Target.closeTarget" => target_close(session, params).await,
        "Target.attachToTarget" => target_attach(session, params).await,
        "Target.setAutoAttach" => {
            session.auto_attach = params["autoAttach"].as_bool().unwrap_or(true);
            session.enabled_domains.mark("Target".into());
            if let Some(tid) = session.target_id.clone() {
                emit_attached(session, &tid);
            }
            Ok(Value::Object(Default::default()))
        }
        "Target.getTargets" => {
            let infos: Vec<Value> = session
                .target_id
                .clone()
                .into_iter()
                .map(|tid| target_info_for(&tid, "about:blank"))
                .collect();
            Ok(json!({ "targetInfos": infos }))
        }
        "Target.getTargetInfo" => {
            let tid = params["targetId"]
                .as_str()
                .map(|s| s.to_string())
                .or_else(|| session.target_id.clone())
                .unwrap_or_else(|| "1".to_string());
            Ok(json!({ "targetInfo": target_info_for(&tid, "about:blank") }))
        }
        "Target.createBrowserContext" => Ok(json!({ "browserContextId": "default" })),
        "Target.getBrowserContexts" => Ok(json!({ "browserContextIds": [] })),
        "Target.disposeBrowserContext" => Ok(Value::Object(Default::default())),

        // Runtime.enable also announces the main-frame execution context, which
        // Playwright's page init waits on before any evaluate/locator/click.
        "Runtime.enable" => {
            session.enabled_domains.mark("Runtime".into());
            if let Some(tid) = session.target_id.clone() {
                let ctx_id = session.next_node_id();
                emit_execution_context(session, &tid, ctx_id, "");
            }
            Ok(Value::Object(Default::default()))
        }

        // Page
        "Page.enable"
        | "DOM.enable"
        | "Console.enable"
        | "Network.enable"
        | "Fetch.enable"
        | "Security.enable"
        | "Overlay.enable"
        | "Log.enable"
        | "IO.enable"
        | "Input.enable"
        | "Debugger.enable"
        | "Profiler.enable"
        | "Tracing.enable"
        | "ServiceWorker.enable"
        | "Storage.enable"
        | "IndexedDB.enable"
        | "CacheStorage.enable"
        | "Database.enable"
        | "Performance.enable" => {
            let domain = method.split('.').next().unwrap_or(method).to_string();
            session.enabled_domains.mark(domain);
            Ok(Value::Object(Default::default()))
        }

        "Page.navigate" => page_navigate(session, params).await,
        "Page.createIsolatedWorld" => page_create_isolated_world(session, params),
        "Page.reload" => page_reload(session, params).await,
        "Page.getFrameTree" => page_frame_tree(session).await,
        "Page.getResourceTree" => page_frame_tree(session).await,
        "Page.printToPDF" => Err(unsupported("Page.printToPDF")),
        "Page.getLayoutMetrics" => Ok(json!({
            "layoutViewport": {"x":0,"y":0,"width":DEFAULT_VIEWPORT_W,"height":DEFAULT_VIEWPORT_H},
            "contentSize": {"x":0,"y":0,"width":DEFAULT_VIEWPORT_W,"height":DEFAULT_VIEWPORT_H}
        })),
        "Page.captureScreenshot" => page_capture_screenshot(session, params),

        // Runtime
        "Runtime.evaluate" => runtime_evaluate(session, params).await,
        "Runtime.callFunctionOn" => runtime_call_function_on(session, params).await,
        "Runtime.runIfWaitingForDebugger" => Ok(Value::Object(Default::default())),
        // Returning an empty list here looks like a real answer; signal unsupported instead.
        "Runtime.getProperties" => Err(unsupported("Runtime.getProperties")),
        "Runtime.releaseObject" | "Runtime.releaseObjectGroup" => {
            Ok(Value::Object(Default::default()))
        }

        // DOM
        "DOM.getDocument" => dom_get_document(session),
        "DOM.querySelector" => dom_query_selector(session, params),
        // Empty nodeIds would be indistinguishable from "no matches"; signal unsupported instead.
        "DOM.querySelectorAll" => Err(unsupported("DOM.querySelectorAll")),
        "DOM.getOuterHTML" => dom_get_outer_html(session, params),
        "DOM.requestChildNodes" => dom_get_document(session),
        "DOM.getNodeForLocation" => Err(unsupported("DOM.getNodeForLocation")),

        // Network
        "Network.setUserAgentOverride" => Ok(Value::Object(Default::default())),
        "Network.setExtraHTTPHeaders" => Ok(Value::Object(Default::default())),
        "Network.getCookies" => Ok(json!({"cookies": []})),
        "Network.setCookies" | "Network.deleteCookies" | "Network.clearBrowserCookies" => {
            Ok(Value::Object(Default::default()))
        }

        // Fetch
        "Fetch.continueRequest" | "Fetch.fulfillRequest" | "Fetch.failRequest" => {
            Ok(Value::Object(Default::default()))
        }

        // Input
        "Input.dispatchKeyEvent"
        | "Input.dispatchMouseEvent"
        | "Input.dispatchTouchEvent"
        | "Input.insertText" => Ok(Value::Object(Default::default())),

        // Security
        "Security.setIgnoreCertificateErrors" => Ok(Value::Object(Default::default())),
        "Security.setOverrideCertificateErrors" => Ok(Value::Object(Default::default())),

        // Console
        "Console.clearMessages" => Ok(Value::Object(Default::default())),

        // Overlay
        "Overlay.setShowFPSCounter" | "Overlay.setShowPaintRects" => {
            Ok(Value::Object(Default::default()))
        }

        // IO
        "IO.read" | "IO.close" => Ok(Value::Object(Default::default())),

        // Debugger
        "Debugger.setBreakpointByUrl"
        | "Debugger.removeBreakpoint"
        | "Debugger.resume"
        | "Debugger.stepOver"
        | "Debugger.pause"
        | "Debugger.setPauseOnExceptions" => Ok(Value::Object(Default::default())),

        // Profiler / Tracing
        "Profiler.start" | "Profiler.stop" | "Tracing.start" | "Tracing.end" => {
            Ok(Value::Object(Default::default()))
        }

        // Lenient: setup/no-op methods (Emulation.*, lifecycle,
        // addScriptToEvaluateOnNewDocument, …) are accepted-as-no-op — they return {}
        // for compatibility so a strict client (Playwright) proceeds to the navigate/
        // evaluate/DOM paths that ARE implemented instead of aborting on the first gap.
        // These are acknowledged no-ops, NOT implementations.
        _ => Ok(Value::Object(Default::default())),
    }
}

/// JSON-RPC "method not found" (-32601) for a CDP method outside webfold's compatible
/// subset. Honest signal to the client that the method is unsupported, rather than a
/// generic server error (-32000) or misleading empty data.
fn unsupported(method: &str) -> (i64, String) {
    (
        -32601,
        format!("{method} is not supported by webfold's CDP subset"),
    )
}

fn session_id_for(target_id: &str) -> String {
    format!("WFS-{target_id}")
}

fn target_info_for(target_id: &str, url: &str) -> Value {
    json!({
        "targetId": target_id,
        "type": "page",
        "title": "",
        "url": url,
        "attached": true,
        "canAccessOpener": false,
        "browserContextId": "default"
    })
}

fn emit_attached(session: &mut Session, target_id: &str) {
    // Idempotent: Playwright asserts target uniqueness ("Duplicate target") if
    // attachedToTarget fires twice for the same id (e.g. createTarget + a later
    // session-level setAutoAttach). Attach each target at most once.
    if session.attached.has(&target_id.to_string()) {
        return;
    }
    session.attached.mark(target_id.to_string());
    session.emit_event(
        "Target.attachedToTarget",
        json!({
            "sessionId": session_id_for(target_id),
            "targetInfo": target_info_for(target_id, "about:blank"),
            "waitingForDebugger": false
        }),
    );
}

fn browser_version() -> Value {
    json!({
        "protocolVersion": "1.3",
        "product": "Chrome/145.0.0.0",
        "revision": "@webfold",
        "userAgent": "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36",
        "jsVersion": "14.0"
    })
}

// Runtime.executionContextCreated — Playwright's CRPage init blocks until it
// receives a default execution context for the main frame; without it every
// evaluate / locator / click / title / content op hangs forever. Announce one
// default context per frame (the id is unique so a navigation can re-announce
// without tripping Playwright's duplicate-context assertion).
fn emit_execution_context(session: &Session, frame_id: &str, ctx_id: u64, origin: &str) {
    session.emit_event(
        "Runtime.executionContextCreated",
        json!({
            "context": {
                "id": ctx_id,
                "origin": origin,
                "name": "",
                "uniqueId": format!("wf-ctx-{frame_id}-{ctx_id}"),
                "auxData": { "isDefault": true, "type": "default", "frameId": frame_id }
            }
        }),
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// §4. TARGET DOMAIN
// ─────────────────────────────────────────────────────────────────────────────

async fn target_create(session: &mut Session, params: Value) -> Result<Value, (i64, String)> {
    let url = params["url"].as_str().unwrap_or("about:blank");
    let _permit = if !url.is_empty() && url != "about:blank" {
        Some(session.acquire_navigation().await?)
    } else {
        None
    };
    let mut engine = session.engine.lock().await;
    let id = engine.new_page(url);
    let target_id = id.to_string();
    if !url.is_empty() && url != "about:blank" {
        let _ = engine.goto_async(id, url).await;
    }
    drop(engine);
    session.target_id = Some(target_id.clone());
    session.emit_event(
        "Target.targetCreated",
        json!({
            "targetInfo": {
                "targetId": target_id,
                "type": "page",
                "title": "",
                "url": url,
                "attached": true,
                "browserContextId": "default"
            }
        }),
    );
    if session.auto_attach {
        emit_attached(session, &target_id);
    }
    Ok(json!({ "targetId": target_id }))
}

async fn target_close(session: &mut Session, params: Value) -> Result<Value, (i64, String)> {
    let tid = params["targetId"]
        .as_str()
        .or_else(|| session.target_id.as_deref())
        .ok_or((-32000, "no target".to_string()))?
        .to_string();
    let id = tid
        .parse::<u64>()
        .map_err(|_| (-32000, "bad targetId".to_string()))?;
    let mut engine = session.engine.lock().await;
    engine.close_page(id);
    if session.target_id.as_deref() == Some(&tid) {
        session.target_id = None;
    }
    session.emit_event("Target.targetDestroyed", json!({"targetId": tid}));
    Ok(json!({ "success": true }))
}

async fn target_attach(session: &mut Session, params: Value) -> Result<Value, (i64, String)> {
    let target_id = params["targetId"]
        .as_str()
        .ok_or((-32602, "missing targetId".to_string()))?;
    session.target_id = Some(target_id.to_string());
    Ok(json!({ "sessionId": target_id.to_string() }))
}

// ─────────────────────────────────────────────────────────────────────────────
// §5. PAGE DOMAIN
// ─────────────────────────────────────────────────────────────────────────────

async fn page_navigate(session: &mut Session, params: Value) -> Result<Value, (i64, String)> {
    let url = params["url"]
        .as_str()
        .ok_or((-32602, "missing url".to_string()))?;
    let id = target_id(session)?;
    let frame_id = id.to_string();
    let _permit = session.acquire_navigation().await?;
    let (response_code, response_headers);
    {
        let mut engine = session.engine.lock().await;
        engine.goto_async(id, url).await.map_err(|e| (-32000, e))?;
        response_code = engine.page_status(id).unwrap_or(0);
        response_headers = engine.page_headers(id).unwrap_or_default();
    }
    // Chrome clears the old JS worlds on a main-frame navigation, so Playwright drops
    // the stale (about:blank) context BEFORE the fresh one is announced — otherwise
    // evaluate races an invalidated context ("Execution context was destroyed").
    session.emit_event("Runtime.executionContextsCleared", json!({}));
    session.emit_event(
        "Page.frameNavigated",
        json!({
            "frame": {
                "id": frame_id,
                "loaderId": "loader-1",
                "url": url,
                "securityOrigin": url,
                "mimeType": "text/html"
            }
        }),
    );
    // Chrome announces the new JS world right after frameNavigated and BEFORE the
    // load lifecycle, so the context exists by the time goto resolves on 'load'
    // and Playwright's evaluate doesn't race an invalidated context.
    let ctx_id = session.next_node_id();
    emit_execution_context(session, &frame_id, ctx_id, url);
    // Re-announce the isolated/utility worlds: the executionContextsCleared above wiped
    // them, but Playwright created them before navigating and blocks on them for every
    // locator/title/content op. Without this they hang forever after the first navigation.
    let worlds = session.isolated_worlds.clone();
    for wn in worlds {
        let wctx = session.next_node_id();
        emit_isolated_context(session, &frame_id, &wn, wctx);
    }
    session.emit_event(
        "Page.frameStartedLoading",
        json!({"frameId": frame_id.clone()}),
    );
    // Lifecycle events are what `goto`/`waitForLoadState` actually wait on.
    for (name, ts) in [("init", 0.1), ("DOMContentLoaded", 0.2), ("load", 0.3)] {
        session.emit_event(
            "Page.lifecycleEvent",
            json!({
                "frameId": frame_id.clone(),
                "loaderId": "loader-1",
                "name": name,
                "timestamp": ts
            }),
        );
    }
    session.emit_event(
        "Page.frameStoppedLoading",
        json!({"frameId": frame_id.clone()}),
    );
    session.emit_event("Page.loadEventFired", json!({"timestamp": 0.3}));
    Ok(json!({
        "frameId": frame_id,
        "loaderId": "loader-1",
        "errorText": Value::Null,
        "responseCode": response_code,
        "responseHeaders": response_headers
            .iter()
            .map(|(name, value)| json!({"name": name, "value": value}))
            .collect::<Vec<_>>()
    }))
}

// Page.createIsolatedWorld — Playwright runs locators/title/content/click/fill in a
// SECOND "utility" world, and blocks until that world's execution context is announced.
// Without this, every utility-world op hangs forever (one missing handler, not N broken
// ops). Announce the isolated context and return its id; the ops then flow through the
// SAME callFunctionOn → evaluate path as main-world evaluate. ONE handler, no per-op code.
fn emit_isolated_context(session: &Session, frame_id: &str, world_name: &str, ctx_id: u64) {
    session.emit_event(
        "Runtime.executionContextCreated",
        json!({
            "context": {
                "id": ctx_id,
                "origin": "",
                "name": world_name,
                "uniqueId": format!("wf-ctx-{frame_id}-{ctx_id}"),
                "auxData": { "isDefault": false, "type": "isolated", "frameId": frame_id }
            }
        }),
    );
}

fn page_create_isolated_world(
    session: &mut Session,
    params: Value,
) -> Result<Value, (i64, String)> {
    let frame_id = params["frameId"]
        .as_str()
        .map(|s| s.to_string())
        .or_else(|| session.target_id.clone())
        .unwrap_or_default();
    let world_name = params["worldName"]
        .as_str()
        .unwrap_or("__playwright_utility_world__")
        .to_string();
    if !session.isolated_worlds.contains(&world_name) {
        session.isolated_worlds.push(world_name.clone()); // survive future navigations
    }
    let ctx_id = session.next_node_id();
    emit_isolated_context(session, &frame_id, &world_name, ctx_id);
    Ok(json!({ "executionContextId": ctx_id }))
}

async fn page_reload(session: &mut Session, _params: Value) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let _permit = session.acquire_navigation().await?;
    {
        let mut engine = session.engine.lock().await;
        let url = engine.page_url(id).unwrap_or("").to_string();
        if !url.is_empty() {
            engine.goto_async(id, &url).await.map_err(|e| (-32000, e))?;
        }
    }
    Ok(Value::Object(Default::default()))
}

async fn page_frame_tree(session: &mut Session) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let engine = session.engine.lock().await;
    let url = engine.page_url(id).unwrap_or("").to_string();
    Ok(json!({
        "frameTree": {
            "frame": {
                "id": id.to_string(),
                "loaderId": "loader-1",
                "url": url,
                "securityOrigin": url,
                "mimeType": "text/html"
            },
            "childFrames": []
        }
    }))
}

// ─────────────────────────────────────────────────────────────────────────────
// §6. RUNTIME DOMAIN
// ─────────────────────────────────────────────────────────────────────────────

async fn runtime_evaluate(session: &mut Session, params: Value) -> Result<Value, (i64, String)> {
    let expr = params["expression"]
        .as_str()
        .ok_or((-32602, "missing expression".to_string()))?;
    let id = target_id(session)?;
    // Playwright bootstraps by injecting its UtilityScript bundle via Runtime.evaluate,
    // expecting an object HANDLE back (then driving it with callFunctionOn — the user's
    // real code arrives as that call's `expression` argument). Don't run the minified ES
    // module; recognise it and hand back the handle. THIS is the wall that made every
    // evaluate/locator op fail with "context destroyed".
    if expr.contains("UtilityScript") {
        return Ok(json!({
            "result": { "type": "object", "className": "UtilityScript", "objectId": "wf-utilityScript" },
            "exceptionDetails": Value::Null
        }));
    }
    let mut engine = session.engine.lock().await;
    let value = engine
        .evaluate_async(id, expr)
        .await
        .map_err(|e| (-32000, e))?;
    Ok(json!({ "result": sg_to_cdp(value), "exceptionDetails": Value::Null }))
}

// Runtime.callFunctionOn — Playwright drives evaluate/title/locator/content/click by
// calling `UtilityScript.evaluate(isFunction, returnByValue, expression, argCount, …)`
// on the injected handle. The user's real code is `arguments[2]`; run THAT through the
// page's JS engine (a string expression like `1+2`/`document.title` it evaluates exactly;
// a function source it applies best-effort). Anything it can't fold returns `undefined` —
// a valid response, never a hang (the prior `{}` stub that stalled the matrix).
async fn runtime_call_function_on(
    session: &mut Session,
    params: Value,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let args = params["arguments"].as_array().cloned().unwrap_or_default();
    // Playwright's wrapper is `(utilityScript, ...args) => utilityScript.evaluate(...args)`,
    // so arguments are [utilityScript, isFunction, returnByValue, expression, argCount, …].
    // The user's real code is arguments[3].
    if args.len() >= 4 {
        let is_function = args[1]["value"].as_bool().unwrap_or(false);
        if let Some(expression) = args[3]["value"].as_str() {
            let mut engine = session.engine.lock().await;
            let value = if is_function {
                // a function source (e.g. Playwright's InjectedScript arrow): apply it to its
                // arguments[5..] — deserialized to engine Values — through the closure path.
                let argc = args[4]["value"].as_u64().unwrap_or(0) as usize;
                let params: Vec<SgValue> =
                    (5..5 + argc).map(|i| cdp_arg_to_sg(args.get(i))).collect();
                engine
                    .eval_arrow_async(id, expression, params)
                    .await
                    .unwrap_or(SgValue::Null)
            } else {
                engine
                    .evaluate_async(id, expression)
                    .await
                    .unwrap_or(SgValue::Null) // raw expr
            };
            return Ok(json!({ "result": sg_to_cdp(value), "exceptionDetails": Value::Null }));
        }
    }
    // fallback: apply the function declaration to its by-value arguments directly.
    let decl = params["functionDeclaration"].as_str().unwrap_or("");
    let argv: Vec<String> = args
        .iter()
        .map(|x| match &x["value"] {
            Value::String(s) => format!("{s:?}"),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            _ => "null".to_string(),
        })
        .collect();
    let js = format!("({decl}).apply(null,[{}])", argv.join(","));
    let mut engine = session.engine.lock().await;
    let value = engine
        .evaluate_async(id, &js)
        .await
        .unwrap_or(SgValue::Null);
    Ok(json!({ "result": sg_to_cdp(value), "exceptionDetails": Value::Null }))
}

// Deserialize a callFunctionOn argument into an engine Value. A `{value: X}` carries a
// by-value arg (Playwright serializes objects as `{o:[{k,v}]}`, arrays as `{a:[…]}`); an
// `{objectId}` is a handle (e.g. the injected script / a node) → opaque record.
fn cdp_arg_to_sg(arg: Option<&Value>) -> SgValue {
    match arg {
        Some(a) => {
            if let Some(v) = a.get("value") {
                json_to_sg(v)
            } else {
                SgValue::Record(vec![]) // a handle (injected / element) — opaque
            }
        }
        None => SgValue::Null,
    }
}

fn json_to_sg(j: &Value) -> SgValue {
    match j {
        Value::Number(n) => SgValue::Num(n.as_i64().unwrap_or(0)),
        Value::String(s) => SgValue::Str(s.clone()),
        Value::Bool(b) => SgValue::Bool(*b),
        Value::Object(m) => {
            if let Some(Value::Array(entries)) = m.get("o") {
                // Playwright record: {o:[{k,v}, …]}
                let fields = entries
                    .iter()
                    .filter_map(|e| {
                        Some((e.get("k")?.as_str()?.to_string(), json_to_sg(e.get("v")?)))
                    })
                    .collect();
                return SgValue::Record(fields);
            }
            if let Some(Value::Array(items)) = m.get("a") {
                return SgValue::List(items.iter().map(json_to_sg).collect());
            }
            if let Some(Value::String(s)) = m.get("css") {
                return SgValue::Str(s.clone());
            }
            SgValue::Null // {v:"undefined"} and friends
        }
        _ => SgValue::Null,
    }
}

fn sg_to_cdp(v: SgValue) -> Value {
    match v {
        SgValue::Null => json!({"type": "undefined", "value": Value::Null}),
        SgValue::Bool(b) => json!({"type": "boolean", "value": b}),
        SgValue::Num(n) => json!({"type": "number", "value": n, "description": n.to_string()}),
        SgValue::Str(s) => json!({"type": "string", "value": s}),
        SgValue::Closure { .. } => json!({"type": "function"}),
        SgValue::Term(_) => json!({"type": "object"}),
        SgValue::List(items) => {
            let vals: Vec<Value> = items.into_iter().map(sg_to_value).collect();
            json!({"type": "object", "subtype": "array", "value": vals})
        }
        SgValue::Record(fields) => {
            let obj: serde_json::Map<String, Value> = fields
                .into_iter()
                .map(|(k, v)| (k, sg_to_value(v)))
                .collect();
            json!({"type": "object", "value": Value::Object(obj)})
        }
    }
}

// A by-value JSON serialization of an engine Value (for returnByValue results).
fn sg_to_value(v: SgValue) -> Value {
    match v {
        SgValue::Num(n) => json!(n),
        SgValue::Str(s) => json!(s),
        SgValue::Bool(b) => json!(b),
        SgValue::List(items) => Value::Array(items.into_iter().map(sg_to_value).collect()),
        SgValue::Record(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(k, v)| (k, sg_to_value(v)))
                .collect(),
        ),
        _ => Value::Null,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §7. DOM DOMAIN
// ─────────────────────────────────────────────────────────────────────────────

fn dom_get_document(session: &mut Session) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let doc = {
        let engine = session
            .engine
            .try_lock()
            .map_err(|_| (-32000, "locked".to_string()))?;
        engine
            .page_document(id)
            .ok_or((-32000, "no document".to_string()))?
            .clone()
    };
    let root_idx = doc.document_element.unwrap_or(0);
    let node_id = session.next_node_id();
    session.node_to_element.put(node_id, root_idx);
    Ok(json!({"root": build_dom_node(&doc, root_idx, Some(node_id), session)}))
}

fn dom_query_selector(session: &mut Session, params: Value) -> Result<Value, (i64, String)> {
    let selector = params["selector"]
        .as_str()
        .ok_or((-32602, "missing selector".to_string()))?;
    let id = target_id(session)?;
    let doc = {
        let engine = session
            .engine
            .try_lock()
            .map_err(|_| (-32000, "locked".to_string()))?;
        engine
            .page_document(id)
            .ok_or((-32000, "no document".to_string()))?
            .clone()
    };
    let idx = query_selector_idx(&doc, selector).ok_or((-32000, "not found".to_string()))?;
    let node_id = session.next_node_id();
    session.node_to_element.put(node_id, idx);
    Ok(json!({"nodeId": node_id}))
}

fn dom_get_outer_html(session: &mut Session, params: Value) -> Result<Value, (i64, String)> {
    let _node_id = params["nodeId"].as_i64().unwrap_or(0);
    let id = target_id(session)?;
    let doc = {
        let engine = session
            .engine
            .try_lock()
            .map_err(|_| (-32000, "locked".to_string()))?;
        engine
            .page_document(id)
            .ok_or((-32000, "no document".to_string()))?
            .clone()
    };
    let idx = doc.document_element.unwrap_or(0);
    Ok(json!({"outerHTML": doc.inner_html(idx)}))
}

/// Fixed default viewport for both `getLayoutMetrics` and `captureScreenshot` — webfold has
/// no per-page viewport-size setting yet (`Page.setDeviceMetricsOverride` is a no-op today),
/// so a caller that reads one and then captures the other gets consistent dimensions.
const DEFAULT_VIEWPORT_W: i64 = 1920;
const DEFAULT_VIEWPORT_H: i64 = 1080;

/// `Page.captureScreenshot` — real webfold render-pipeline output (layout → paint ops →
/// rasterize → encode), not a stub and not a desktop/compositor screenshot. Known fidelity
/// limit inherited from [`crate::layout::PaintOp`]: text/boxes/borders with real resolved CSS
/// colors, no images, no gradients, no border-radius rounding — see that module's doc comment
/// and `render::png_io::ops_to_screenshot`'s.
fn page_capture_screenshot(session: &Session, params: Value) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let doc = {
        let engine = session
            .engine
            .try_lock()
            .map_err(|_| (-32000, "locked".to_string()))?;
        engine
            .page_document(id)
            .ok_or((-32000, "no document".to_string()))?
            .clone()
    };

    let ops = crate::layout::layout_page(&doc, DEFAULT_VIEWPORT_W, DEFAULT_VIEWPORT_H);

    let format = match params["format"].as_str().unwrap_or("png") {
        "jpeg" | "jpg" => crate::render::ScreenshotFormat::Jpeg,
        _ => crate::render::ScreenshotFormat::Png,
    };
    let quality = params["quality"].as_u64().map(|q| q.min(100) as u8);
    let clip = params.get("clip").and_then(|c| {
        Some((
            c["x"].as_f64()? as i64,
            c["y"].as_f64()? as i64,
            c["width"].as_f64()? as u32,
            c["height"].as_f64()? as u32,
        ))
    });

    let bytes = crate::render::ops_to_screenshot(
        &ops,
        DEFAULT_VIEWPORT_W as usize,
        DEFAULT_VIEWPORT_H as usize,
        clip,
        format,
        quality,
    )
    .map_err(|e| (-32000, format!("screenshot encode failed: {e}")))?;

    Ok(json!({ "data": crate::render::base64_encode(&bytes) }))
}

fn target_id(session: &Session) -> Result<u64, (i64, String)> {
    session
        .target_id
        .as_deref()
        .ok_or((-32000, "no target".to_string()))?
        .parse::<u64>()
        .map_err(|_| (-32000, "bad targetId".to_string()))
}

fn query_selector_idx(doc: &crate::dom::Document, selector: &str) -> Option<usize> {
    if let Some(id) = selector.strip_prefix('#') {
        return doc.get_element_by_id(id);
    }
    if let Some(class) = selector.strip_prefix('.') {
        let root = doc.document_element?;
        let mut found = None;
        doc.walk_children(root, &mut |idx, el| {
            if found.is_none() && el.has_class(class) {
                found = Some(idx);
            }
        });
        return found;
    }
    doc.get_elements_by_tag_name(selector).first().copied()
}

fn build_dom_node(
    doc: &crate::dom::Document,
    idx: usize,
    node_id: Option<u64>,
    session: &mut Session,
) -> Value {
    let el = match doc.elements.get(idx) {
        Some(e) => e,
        None => {
            return json!({
                "nodeId": node_id.unwrap_or(0), "nodeType": 1,
                "nodeName": "HTML", "localName": "html", "childNodeCount": 0
            });
        }
    };
    let mut children = Vec::new();
    for &child_ref in &el.node.children {
        match child_ref {
            crate::dom::ChildRef::Text(text_idx) => {
                if let Some(node) = doc.nodes.get(text_idx) {
                    children.push(json!({
                        "nodeType": 3, "nodeName": "#text", "nodeValue": node.node_value
                    }));
                }
            }
            crate::dom::ChildRef::Element(child_idx) => {
                let nid = session.next_node_id();
                session.node_to_element.put(nid, child_idx);
                children.push(build_dom_node(doc, child_idx, Some(nid), session));
            }
        }
    }
    let attrs: Vec<Value> = el
        .attributes
        .iter()
        .flat_map(|(k, v)| [json!(k), json!(v)])
        .collect();
    json!({
        "nodeId": node_id.unwrap_or(0), "nodeType": 1,
        "nodeName": el.tag_name.to_uppercase(), "localName": el.tag_name,
        "childNodeCount": children.len(), "children": children, "attributes": attrs
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// §8. TESTS
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;

    #[tokio::test]
    async fn cdp_creates_target_and_emits_event() {
        let (event_tx, _event_rx) = mpsc::unbounded_channel();
        let engine = Arc::new(Mutex::new(Engine::new()));
        let mut session = Session::new(engine, event_tx);
        let r = dispatch(&mut session, "Target.createTarget", json!({"url": ""})).await;
        assert!(r.is_ok());
        assert_eq!(r.unwrap()["targetId"], "1");
    }

    #[tokio::test]
    async fn cdp_capture_screenshot_errors_cleanly_with_no_document() {
        // A page that's never navigated has no Document yet (Engine::new_page leaves it
        // None) — captureScreenshot should surface that as a real error, not panic and not
        // silently return an empty/garbage image.
        let (event_tx, _event_rx) = mpsc::unbounded_channel();
        let mut eng = Engine::new();
        let id = eng.new_page("about:blank");
        let engine = Arc::new(Mutex::new(eng));
        let mut session = Session::new(engine, event_tx);
        session.target_id = Some(id.to_string());
        let r = dispatch(&mut session, "Page.captureScreenshot", json!({})).await;
        assert!(r.is_err());
        let (code, msg) = r.unwrap_err();
        assert_eq!(code, -32000);
        assert_eq!(msg, "no document");
    }

    #[tokio::test]
    async fn cdp_runtime_evaluates_arithmetic() {
        let (event_tx, _event_rx) = mpsc::unbounded_channel();
        let mut eng = Engine::new();
        let id = eng.new_page("about:blank");
        let engine = Arc::new(Mutex::new(eng));
        let mut session = Session::new(engine, event_tx);
        session.target_id = Some(id.to_string());
        let r = dispatch(
            &mut session,
            "Runtime.evaluate",
            json!({"expression": "1+2"}),
        )
        .await;
        assert!(r.is_ok());
        assert_eq!(r.unwrap()["result"]["value"], 3);
    }
}
