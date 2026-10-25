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
//! HashTrinity faces:
//!   NB (Set)    = enabled domains, blocked origins
//!   B  (Map)    = session id → Session, target id → Page
//!   Event log (buffer)           = events, console messages, network log
//!   4th (Graph) = frame tree / page adjacency

use crate::engine::Engine;
use crate::substrate::Value as SgValue;
use crate::syscall::url_to_origin as origin_for_url;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::sync::Mutex;
use tokio::sync::Semaphore;
use tokio::time::{timeout, Duration};
use tokio_tungstenite::{accept_async, tungstenite::Message, WebSocketStream};

mod caps;
mod cookies;
mod dispatch;
mod dom;
mod domains;
mod emulation;
mod held;
mod input;
mod inspect;
mod lifecycle;
#[cfg(feature = "secrets")]
mod login;
mod network;
mod page;
mod pw;
pub(crate) use pw::{call_page_function, run_page_script};
mod runtime;
mod session;
mod target;
#[cfg(test)]
mod tests;

pub use caps::capabilities_json;
#[cfg(feature = "secrets")]
pub use login::LoginCredential;
use cookies::*;
use dispatch::*;
use dom::*;
use emulation::*;
use input::*;
use inspect::*;
use lifecycle::*;
use network::*;
use page::*;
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

type WsStream = WebSocketStream<tokio::net::TcpStream>;

/// Bind `addr` and serve CDP connections forever.
pub async fn serve(engine: Engine, addr: &str) -> Result<(), String> {
    serve_with_profile(engine, addr, None).await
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
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let engine = engine.clone();
                let navigation_gate = navigation_gate.clone();
                let profile = profile.clone();
                tokio::spawn(async move {
                    match accept_async(stream).await {
                        Ok(ws) => {
                            let (tx, rx) = ws.split();
                            let (event_tx, event_rx) = mpsc::unbounded_channel();
                            let mut session = Session::with_gate(engine, event_tx, navigation_gate);
                            if let Some(profile) = profile {
                                session.attach_profile(profile);
                            }
                            message_loop(tx, rx, session, event_rx)
                            .await;
                        }
                        Err(e) => eprintln!("cdp ws accept: {e}"),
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
    mut tx: SplitSink<WsStream, Message>,
    mut rx: SplitStream<WsStream>,
    mut session: Session,
    mut event_rx: mpsc::UnboundedReceiver<Value>,
) {
    loop {
        tokio::select! {
            biased;
            msg = rx.next() => {
                let text = match msg {
                    Some(Ok(Message::Text(t))) => t.to_string(),
                    Some(Ok(Message::Binary(b))) => match String::from_utf8(b.to_vec()) {
                        Ok(s) => s,
                        Err(_) => continue,
                    },
                    Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => continue,
                    Some(Ok(Message::Close(_))) | None => return,
                    Some(Err(e)) => {
                        eprintln!("cdp recv: {e}");
                        return;
                    }
                };
                let resp = handle_message(&mut session, &text).await;
                let closing = session.closing;
                // Chrome emits events (targetCreated, attachedToTarget) BEFORE the
                // triggering command's response. Drain them first so a flatten-mode
                // client (Playwright) registers the page before createTarget resolves.
                while let Ok(ev) = event_rx.try_recv() {
                    send_json(&mut tx, &ev).await;
                }
                if let Some(resp) = resp {
                    send_json(&mut tx, &resp).await;
                }
                session.sync_profile();
                if closing {
                    let _ = tx.send(Message::Close(None)).await;
                    return;
                }
            }
            event = event_rx.recv() => {
                if let Some(ev) = event {
                    send_json(&mut tx, &ev).await;
                }
                // A deferred navigation finishes between messages; its Set-Cookie lands here.
                session.sync_profile();
            }
        }
    }
}

async fn send_json(tx: &mut SplitSink<WsStream, Message>, val: &Value) {
    if let Ok(text) = serde_json::to_string(val) {
        let _ = tx.send(Message::Text(text.into())).await;
    }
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

/// Sign in with the kleis credential `login/<name>` in a fresh in-process engine, no CDP client needed,
/// and (with a profile) keep what the login set. Returns `{state, steps, url, detail?}`; never a secret.
#[cfg(feature = "secrets")]
pub async fn login_in_process(
    name: &str,
    url: Option<&str>,
    profile: Option<Arc<crate::profile::Profile>>,
) -> Result<Value, String> {
    let engine = Arc::new(Mutex::new(Engine::new()));
    let (tx, _rx) = mpsc::unbounded_channel();
    let mut session = Session::with_gate(engine, tx, Arc::new(Semaphore::new(1)));
    if let Some(p) = profile {
        session.attach_profile(p);
    }
    dispatch::dispatch(&mut session, "Target.createTarget", json!({ "url": "about:blank" }))
        .await
        .map_err(|(_, m)| m)?;
    let mut params = json!({ "credential": name });
    if let Some(u) = url {
        params["url"] = json!(u);
    }
    let out = dispatch::dispatch(&mut session, "webfold.login", params).await.map_err(|(_, m)| m)?;
    session.sync_profile();
    Ok(out)
}
