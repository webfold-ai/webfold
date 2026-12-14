//! Page lifecycle events, scripts that run before every document, dialogs, bindings and the
//! console/exception stream that page code produces.

use super::*;
use std::sync::OnceLock;
use std::time::Instant;

/// Seconds on a process-local monotonic clock (CDP `MonotonicTime`).
pub(super) fn monotonic_seconds() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Wall-clock milliseconds since the epoch (CDP `Runtime.Timestamp`).
pub(super) fn epoch_millis() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

impl Session {
    /// Start a new document load for page `id` and return its loader id.
    pub(super) fn begin_navigation(&mut self, id: u64) -> String {
        let st = self.page_state(id);
        st.loader_seq += 1;
        st.loader_id = format!("wfl-{id}-{}", st.loader_seq);
        st.loader_id.clone()
    }

    /// The loader of the page's current document: the committed one, or (before any commit)
    /// the latest, created for the initial document when there is none.
    pub(super) fn loader_id(&mut self, id: u64) -> String {
        let st = self.page_state(id);
        if !st.committed_loader.is_empty() {
            return st.committed_loader.clone();
        }
        if st.loader_id.is_empty() {
            st.loader_seq += 1;
            st.loader_id = format!("wfl-{id}-{}", st.loader_seq);
            // The initial document is already committed.
            st.committed_loader.clone_from(&st.loader_id);
        }
        st.loader_id.clone()
    }

    /// The domains page `id`'s flatten-mode session has enabled.
    pub(super) fn delivery(&mut self, id: u64) -> held::Delivery {
        let st = self.page_state(id);
        held::Delivery {
            page: st.page_enabled,
            lifecycle: st.lifecycle_enabled,
            runtime: st.runtime_enabled,
        }
    }

    /// `Page.lifecycleEvent` for navigation event `code`, sent only when the page's enables
    /// deliver it (`cdp_nav_event_delivered`).
    pub(super) fn emit_lifecycle(&mut self, id: u64, frame_id: &str, loader_id: &str, code: u8) {
        if !self.delivery(id).sends(code) {
            return;
        }
        self.emit_event(
            "Page.lifecycleEvent",
            json!({
                "frameId": frame_id,
                "loaderId": loader_id,
                "name": held::nav::lifecycle_name(code),
                "timestamp": monotonic_seconds(),
            }),
        );
    }

    /// The event `method` for navigation event `code`, sent only when the page's enables
    /// deliver it.
    pub(super) fn emit_nav_event(&mut self, id: u64, code: u8, method: &str, params: Value) {
        if self.delivery(id).sends(code) {
            self.emit_event(method, params);
        }
    }

    /// Announce a fresh default execution context for `frame_id` (and the isolated worlds the
    /// client created earlier) after `executionContextsCleared`.
    pub(super) fn announce_contexts(&mut self, id: u64, frame_id: &str, origin: &str) {
        self.page_state(id).contexts.clear();
        let announce = self.delivery(id).sends(held::nav::CONTEXT_CREATED);
        let ctx_id = self.next_node_id();
        let unique = format!("wf-ctx-{frame_id}-{ctx_id}");
        let st = self.page_state(id);
        st.contexts.push((ctx_id, unique, String::new()));
        st.main_context = Some(ctx_id);
        if announce {
            emit_execution_context(self, frame_id, ctx_id, origin);
        }
        let worlds = self.isolated_worlds.clone();
        for wn in worlds {
            let wctx = self.next_node_id();
            self.page_state(id).contexts.push((
                wctx,
                format!("wf-ctx-{frame_id}-{wctx}"),
                wn.clone(),
            ));
            if announce {
                emit_isolated_context(self, frame_id, &wn, wctx);
            }
        }
    }

    /// Close any dialog still open (a navigation dismisses it, as Chrome does).
    pub(super) fn dismiss_open_dialog(&mut self, id: u64) {
        if self.page_state(id).open_dialog.take().is_some() {
            self.emit_event(
                "Page.javascriptDialogClosed",
                json!({"result": false, "userInput": ""}),
            );
        }
    }
}

/// How a document came to exist, which decides the events around its load.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LoadKind {
    /// A new document committed (navigate, reload, history entry).
    NewDocument,
    /// Same frame, same loader: `Page.setDocumentContent`.
    ContentReplaced,
}

/// Emit the rest of a document load, in the code order of `MoliSpec.HeldCdp`: the stale
/// contexts are cleared, the document is navigated, its contexts are announced, it commits,
/// `DOMContentLoaded` and `load` fire, the page stops loading, and then the network is idle.
/// Each event is sent only when the page's enables deliver it. The two starting events
/// (`frameStartedLoading`, `init`) are sent when the navigation begins.
pub(super) fn emit_load_events(
    session: &mut Session,
    id: u64,
    url: &str,
    loader_id: &str,
    kind: LoadKind,
) {
    let frame_id = id.to_string();
    // The document was replaced: node ids, search results and scroll position are stale.
    session.nodes.forget_page(id);
    {
        let st = session.page_state(id);
        st.forced_pseudo.clear();
        // The document reached commit and every load event below: a lifecycle replay and the
        // mixed-content audit follow it.
        st.committed_loader = loader_id.to_string();
        st.document_seq += 1;
        st.eval_globals.clear();
    }
    if kind == LoadKind::NewDocument {
        let st = session.page_state(id);
        st.scroll_x = 0;
        st.scroll_y = 0;
        st.input_files.clear();
        // Chrome clears the old JS worlds on a main-frame navigation, so Playwright drops
        // the stale context BEFORE the fresh one is announced.
        session.emit_nav_event(
            id,
            held::nav::CONTEXTS_CLEARED,
            "Runtime.executionContextsCleared",
            json!({}),
        );
        session.emit_nav_event(
            id,
            held::nav::FRAME_NAVIGATED,
            "Page.frameNavigated",
            json!({
                "frame": {
                    "id": frame_id,
                    "loaderId": loader_id,
                    "url": url,
                    "domainAndRegistry": "",
                    "securityOrigin": origin_for_url(url),
                    "mimeType": "text/html",
                    "secureContextType": "InsecureScheme",
                    "crossOriginIsolatedContextType": "NotIsolated",
                    "gatedAPIFeatures": []
                }
            }),
        );
        session.announce_contexts(id, &frame_id, url);
        // the old document's node tree is gone: a client that mirrors it (chromedp) asks for the new one
        if session.enabled_domains.has(&"DOM".to_string()) {
            session.emit_event("DOM.documentUpdated", json!({}));
        }
        session.emit_lifecycle(id, &frame_id, loader_id, held::nav::COMMIT);
    }
    session.emit_nav_event(
        id,
        held::nav::DOM_CONTENT_EVENT_FIRED,
        "Page.domContentEventFired",
        json!({"timestamp": monotonic_seconds()}),
    );
    session.emit_lifecycle(id, &frame_id, loader_id, held::nav::DOM_CONTENT_LOADED);
    session.emit_nav_event(
        id,
        held::nav::LOAD_EVENT_FIRED,
        "Page.loadEventFired",
        json!({"timestamp": monotonic_seconds()}),
    );
    session.emit_lifecycle(id, &frame_id, loader_id, held::nav::LOAD);
    session.emit_nav_event(
        id,
        held::nav::FRAME_STOPPED_LOADING,
        "Page.frameStoppedLoading",
        json!({"frameId": frame_id}),
    );
    session.emit_lifecycle(id, &frame_id, loader_id, held::nav::NETWORK_ALMOST_IDLE);
    session.emit_lifecycle(id, &frame_id, loader_id, held::nav::NETWORK_IDLE);
}

/// The `Page.navigate` error text Chrome would report for a failed fetch.
pub(super) fn net_error_text(error: &str) -> &'static str {
    let e = error.to_ascii_lowercase();
    if e.contains("connection refused") {
        "net::ERR_CONNECTION_REFUSED"
    } else if e.starts_with("refused") {
        "net::ERR_BLOCKED_BY_CLIENT"
    } else if e.contains("timeout") || e.contains("timed out") {
        "net::ERR_TIMED_OUT"
    } else if e.contains("dns") || e.contains("resolve") || e.contains("no such host") {
        "net::ERR_NAME_NOT_RESOLVED"
    } else if e.contains("tls") || e.contains("certificate") {
        "net::ERR_CERT_AUTHORITY_INVALID"
    } else {
        "net::ERR_FAILED"
    }
}

/// Push the page's registered init scripts into the engine (document order).
pub(super) async fn sync_init_scripts(session: &mut Session, id: u64) -> Result<(), (i64, String)> {
    let scripts: Vec<String> = session
        .page_state(id)
        .init_scripts
        .iter()
        .map(|(_, src)| src.clone())
        .collect();
    let mut engine = session.engine.lock().await;
    engine
        .set_init_scripts(id, scripts)
        .map_err(|e| (-32000, e))
}

pub(super) async fn page_add_script(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let source = params["source"]
        .as_str()
        .ok_or((-32602, "missing source".to_string()))?
        .to_string();
    let id = target_id(session)?;
    let st = session.page_state(id);
    st.next_script_id += 1;
    let identifier = st.next_script_id.to_string();
    st.init_scripts.push((identifier.clone(), source.clone()));
    sync_init_scripts(session, id).await?;
    // `runImmediately` also runs it in the current document.
    if params["runImmediately"].as_bool().unwrap_or(false) {
        let mut engine = session.engine.lock().await;
        if let Err(e) = engine.evaluate_async(id, &source).await {
            return Err((-32000, e));
        }
    }
    Ok(json!({ "identifier": identifier }))
}

pub(super) async fn page_remove_script(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let identifier = params["identifier"]
        .as_str()
        .ok_or((-32602, "missing identifier".to_string()))?
        .to_string();
    let id = target_id(session)?;
    let st = session.page_state(id);
    let before = st.init_scripts.len();
    st.init_scripts.retain(|(i, _)| *i != identifier);
    if st.init_scripts.len() == before {
        return Err((-32602, format!("no script with identifier {identifier}")));
    }
    sync_init_scripts(session, id).await?;
    Ok(empty())
}

pub(super) fn page_set_lifecycle_events_enabled(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let on = params["enabled"].as_bool().unwrap_or(false);
    session.page_state(id).lifecycle_enabled = on;
    // Enabling re-sends the events the current document already reached, in code order
    // (`cdp_lifecycle_replayed`). It does not wait for `Page.enable`. A navigation that has not
    // committed (paused, or ending as a download or a failure) reached none of them.
    if on {
        let loader = session.page_state(id).committed_loader.clone();
        if !loader.is_empty() {
            let frame_id = id.to_string();
            for code in held::replayed_lifecycle_codes() {
                session.emit_event(
                    "Page.lifecycleEvent",
                    json!({
                        "frameId": frame_id,
                        "loaderId": loader,
                        "name": held::nav::lifecycle_name(code),
                        "timestamp": monotonic_seconds(),
                    }),
                );
            }
        }
    }
    Ok(empty())
}

pub(super) fn page_set_intercept_file_chooser(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    session.page_state(id).intercept_file_chooser = params["enabled"].as_bool().unwrap_or(false);
    Ok(empty())
}

/// `Page.setDocumentContent`: replace the frame's document, run init and document scripts, and
/// fire the load events for the (unchanged) loader.
pub(super) async fn page_set_document_content(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let html = params["html"]
        .as_str()
        .ok_or((-32602, "missing html".to_string()))?;
    let id = target_id(session)?;
    {
        let mut engine = session.engine.lock().await;
        engine
            .set_document_content(id, html)
            .await
            .map_err(|e| (-32000, e))?;
    }
    let url = session_url(session, id).await;
    let loader = session.loader_id(id);
    session.emit_nav_event(
        id,
        held::nav::FRAME_STARTED_LOADING,
        "Page.frameStartedLoading",
        json!({"frameId": id.to_string()}),
    );
    emit_load_events(session, id, &url, &loader, LoadKind::ContentReplaced);
    flush_page_events(session, id).await;
    Ok(empty())
}

pub(super) async fn session_url(session: &Session, id: u64) -> String {
    let engine = session.engine.lock().await;
    engine.page_url(id).unwrap_or("").to_string()
}

pub(super) async fn page_bring_to_front(session: &mut Session) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    domains::set_front(session, Some(id)).await;
    Ok(empty())
}

/// `Page.handleJavaScriptDialog`. The runtime is synchronous, so the page code that raised the
/// dialog has already continued with the dismissed default; this acknowledges the open dialog
/// and reports it closed, which is what a client's dialog handler waits for.
pub(super) async fn page_handle_dialog(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let accept = params["accept"]
        .as_bool()
        .ok_or((-32602, "missing accept".to_string()))?;
    let dialog = session
        .page_state(id)
        .open_dialog
        .take()
        .ok_or((-32000, "No dialog is showing".to_string()))?;
    let user_input = if accept && dialog.kind == "prompt" {
        params["promptText"]
            .as_str()
            .map(ToString::to_string)
            .unwrap_or(dialog.default_prompt)
    } else {
        String::new()
    };
    session.emit_event(
        "Page.javascriptDialogClosed",
        json!({"result": accept, "userInput": user_input}),
    );
    // A dispatch that stopped at this dialog runs again with the answer.
    let answered = if dialog.kind == "prompt" && accept {
        Some(user_input.clone())
    } else {
        None
    };
    let resumed = {
        let mut engine = session.engine.lock().await;
        crate::cdp::resume_dispatch(&mut engine, id, &dialog.kind, accept, answered)
    };
    if resumed {
        flush_page_events(session, id).await;
    } else {
        let text = if dialog.kind == "prompt" && accept {
            Some(user_input.clone())
        } else {
            None
        };
        session
            .engine
            .lock()
            .await
            .record_dialog_answer(id, &dialog.kind, accept, text);
    }
    Ok(empty())
}

/// Announce what page code did since the last flush: console lines, uncaught exceptions,
/// binding calls and dialogs. Call after anything that may have run page script.
/// The page's notes — navigations it asked for, windows it opened, file choosers — as events. A requested navigation is
/// announced before it is carried out: a client that sees the commit first never finishes waiting for it.
pub(super) async fn emit_notes(session: &mut Session, id: u64) {
    let notes = session.engine.lock().await.take_notes(id);
    for note in notes {
        use crate::engine::PageNote;
        match note {
            PageNote::WithinDocument(u, kind) => session.emit_event(
                "Page.navigatedWithinDocument",
                json!({"frameId": id.to_string(), "url": u, "navigationType": kind}),
            ),
            PageNote::RequestedNavigation(u, reason) => session.emit_event(
                "Page.frameRequestedNavigation",
                json!({"frameId": id.to_string(), "reason": reason, "url": u, "disposition": "currentTab"}),
            ),
            PageNote::WindowOpen(u, name) => {
                session.emit_event(
                    "Page.windowOpen",
                    json!({"url": u, "windowName": name, "windowFeatures": [], "userGesture": false}),
                );
                session.pending_opens.push(u);
            }
            PageNote::FileChooser(el, multiple) => {
                if session.page_state(id).intercept_file_chooser {
                    let node = session.nodes.id_for(id, NodeRef::Element(el));
                    session.emit_event(
                        "Page.fileChooserOpened",
                        json!({"frameId": id.to_string(), "mode": if multiple { "selectMultiple" } else { "selectSingle" }, "backendNodeId": node}),
                    );
                }
            }
        }
    }
}

pub(super) async fn flush_page_events(session: &mut Session, id: u64) {
    // the page's due work and frames now; a navigation its script asked for waits until the response is out
    pw::glue::run_due_work(session, id).await;
    pw::glue::process_frames(session, id).await;
    push_env(session, id).await;
    let pauses = session.engine.lock().await.new_pauses(id);
    for p in pauses {
        let mut headers = serde_json::Map::new();
        for (k, v) in &p.headers {
            headers.insert(k.clone(), json!(v));
        }
        // `Network.setExtraHTTPHeaders` goes out with every request (the request's own win)
        for (k, v) in session.page_state(id).net.extra_headers.clone() {
            if !headers.keys().any(|h| h.eq_ignore_ascii_case(&k)) {
                headers.insert(k, json!(v));
            }
        }
        if session.page_state(id).net.enabled {
            // the request is a network request too: clients pair the two events by `networkId`
            session.emit_event(
                "Network.requestWillBeSent",
                json!({
                    "requestId": format!("wfr-{id}-{}", p.token),
                    "loaderId": "",
                    "documentURL": "",
                    "request": {
                        "url": p.url, "method": p.method, "headers": headers.clone(),
                        "initialPriority": "High", "referrerPolicy": "strict-origin-when-cross-origin",
                        "hasPostData": p.post.is_some(), "postData": p.post,
                    },
                    "timestamp": 0.0,
                    "wallTime": 0.0,
                    "initiator": {"type": "script"},
                    "type": p.resource_type,
                    "frameId": id.to_string(),
                    "hasUserGesture": false,
                }),
            );
        }
        let request = json!({
            "url": p.url,
            "method": p.method,
            "headers": headers,
            "initialPriority": "High",
            "referrerPolicy": "strict-origin-when-cross-origin",
            "hasPostData": p.post.is_some(),
            "postData": p.post,
        });
        let request_id = format!("fetch-sub-{id}-{}", p.token);
        if let Some((scheme, realm)) = &p.auth {
            let origin = {
                let (s, rest) = p.url.split_once("://").unwrap_or(("", &p.url));
                format!("{s}://{}", rest.split(['/', '?', '#']).next().unwrap_or(""))
            };
            session.emit_event(
                "Fetch.authRequired",
                json!({
                    "requestId": request_id,
                    "request": request,
                    "frameId": id.to_string(),
                    "resourceType": p.resource_type,
                    "authChallenge": {"source": "Server", "origin": origin, "scheme": scheme, "realm": realm},
                }),
            );
            continue;
        }
        let mut paused = json!({
            "requestId": request_id,
            "request": request,
            "frameId": id.to_string(),
            "resourceType": p.resource_type,
            "networkId": format!("wfr-{id}-{}", p.token),
        });
        if let Some((status, response_headers)) = &p.response {
            paused["responseStatusCode"] = json!(status);
            paused["responseStatusText"] = json!("");
            paused["responseHeaders"] = json!(response_headers
                .iter()
                .map(|(k, v)| json!({"name": k, "value": v}))
                .collect::<Vec<_>>());
        }
        session.emit_event("Fetch.requestPaused", paused);
    }
    // Once per document load (a new document or replaced content): the mixed-content audit of
    // the loaded document.
    let document = session.page_state(id).document_seq;
    if document != 0 && session.page_state(id).audited_document != document {
        session.page_state(id).audited_document = document;
        let url = session
            .engine
            .lock()
            .await
            .page_url(id)
            .unwrap_or("")
            .to_string();
        domains::audit_document(session, id, &url).await;
    }
    let (console, errors, bindings, dialogs, url) = {
        let seen = session.page_state(id).console_seen;
        let mut engine = session.engine.lock().await;
        let console = engine.console_since(id, seen);
        (
            console,
            engine.take_script_errors(id),
            engine.take_binding_calls(id),
            engine.take_dialog_requests(id),
            engine.page_url(id).unwrap_or("").to_string(),
        )
    };
    announce_info_change(session, id).await;
    let ctx = session.page_state(id).main_context.unwrap_or(0);
    session.page_state(id).console_seen += console.len();
    for line in console {
        // one call frame, as in Chrome: chromedriver reads the first and crashes on an empty trace
        session.emit_event(
            "Runtime.consoleAPICalled",
            json!({
                "type": "log",
                "args": [{"type": "string", "value": line}],
                "executionContextId": ctx,
                "timestamp": epoch_millis(),
                "stackTrace": {"callFrames": [{"functionName": "", "scriptId": "0", "url": url, "lineNumber": 0, "columnNumber": 0}]}
            }),
        );
    }
    emit_notes(session, id).await;
    let refused = session.engine.lock().await.take_csp_violations(id);
    for v in refused {
        let url = session
            .engine
            .lock()
            .await
            .page_url(id)
            .unwrap_or("")
            .to_string();
        domains::audit_issue(
            session,
            id,
            json!({
                "code": "ContentSecurityPolicyIssue",
                "details": {"contentSecurityPolicyIssueDetails": {
                    "isReportOnly": false,
                    "contentSecurityPolicyViolationType": if v.blocked == "inline" { "kInlineViolation" } else { "kURLViolation" },
                    "blockedURL": if v.blocked == "inline" { Value::Null } else { json!(v.blocked) },
                    "violatedDirective": v.directive,
                    "violatingNodeId": Value::Null,
                }}
            }),
        );
        let what = if v.blocked != "inline" {
            format!("load the script '{}'", v.blocked)
        } else if v.directive.ends_with("attr") {
            "execute inline event handler".to_string()
        } else {
            "execute inline script".to_string()
        };
        domains::log_entry(
            session,
            id,
            6,
            "error",
            &format!(
                "Refused to {what} because it violates the following Content Security Policy directive: \"{}\". Either the 'unsafe-inline' keyword, a hash ('sha256-...'), or a nonce ('nonce-...') is required to enable inline execution.",
                v.policy
            ),
            &url,
        );
    }
    if session.engine.lock().await.take_sw_dirty() {
        super::extras::sw_announce(session).await;
    }
    let compiled = session.engine.lock().await.take_script_log(id);
    if session.enabled_domains.has(&"Debugger".to_string()) {
        for (source, parsed) in compiled {
            debugger::script_seen(session, id, &source, None, parsed);
        }
    }
    let profile_events = session.engine.lock().await.take_profile_events(id);
    if session.enabled_domains.has(&"Profiler".to_string()) {
        for (n, (started, title, profile)) in profile_events.into_iter().enumerate() {
            let location = json!({"scriptId": "0", "lineNumber": 0, "columnNumber": 0});
            let pid = format!("{}", n + 1);
            if started {
                session.emit_event(
                    "Profiler.consoleProfileStarted",
                    json!({"id": pid, "location": location, "title": title}),
                );
            } else {
                session.emit_event(
                    "Profiler.consoleProfileFinished",
                    json!({"id": pid, "location": location, "profile": profile, "title": title}),
                );
            }
        }
    }
    let live_notes = session.engine.lock().await.take_live_notes(id);
    if session.page_state(id).net.enabled {
        use crate::cdp::LiveNote;
        let ts = epoch_millis() / 1000.0;
        for note in live_notes {
            match note {
                LiveNote::Created { id: rid, url } => session.emit_event("Network.webSocketCreated", json!({"requestId": rid, "url": url, "initiator": {"type": "script"}})),
                LiveNote::HandshakeRequest { id: rid, headers } => {
                    let h: serde_json::Map<String, Value> = headers.into_iter().map(|(k, v)| (k, json!(v))).collect();
                    session.emit_event("Network.webSocketWillSendHandshakeRequest", json!({"requestId": rid, "timestamp": ts, "wallTime": ts, "request": {"headers": h}}));
                }
                LiveNote::HandshakeResponse { id: rid, status, headers, request_headers } => {
                    let h: serde_json::Map<String, Value> = headers.into_iter().map(|(k, v)| (k, json!(v))).collect();
                    let rh: serde_json::Map<String, Value> = request_headers.into_iter().map(|(k, v)| (k, json!(v))).collect();
                    session.emit_event(
                        "Network.webSocketHandshakeResponseReceived",
                        json!({"requestId": rid, "timestamp": ts, "response": {"status": status, "statusText": "Switching Protocols", "headers": h, "requestHeaders": rh}}),
                    );
                }
                LiveNote::Frame { id: rid, sent, text, payload } => session.emit_event(
                    if sent { "Network.webSocketFrameSent" } else { "Network.webSocketFrameReceived" },
                    json!({"requestId": rid, "timestamp": ts, "response": {"opcode": if text { 1 } else { 2 }, "mask": sent, "payloadData": payload}}),
                ),
                LiveNote::FrameError { id: rid, message } => session.emit_event("Network.webSocketFrameError", json!({"requestId": rid, "timestamp": ts, "errorMessage": message})),
                LiveNote::Closed { id: rid } => session.emit_event("Network.webSocketClosed", json!({"requestId": rid, "timestamp": ts})),
                LiveNote::Sse { id: rid, event, event_id, data } => {
                    session.emit_event("Network.eventSourceMessageReceived", json!({"requestId": rid, "timestamp": ts, "eventName": event, "eventId": event_id, "data": data}))
                }
            }
        }
    }
    let dom_events = session.engine.lock().await.take_dom_log(id);
    super::dom::emit_dom_events(session, id, dom_events).await;
    for (ty, args) in session.engine.lock().await.take_console_calls(id) {
        let args: Vec<Value> = args
            .iter()
            .map(|a| {
                let mut o = pw::describe(a, "");
                if o["objectId"] == "" {
                    o.as_object_mut().map(|m| m.remove("objectId"));
                }
                o
            })
            .collect();
        session.emit_event(
            "Runtime.consoleAPICalled",
            json!({
                "type": ty,
                "args": args,
                "executionContextId": ctx,
                "timestamp": epoch_millis(),
                "stackTrace": {"callFrames": [{"functionName": "", "scriptId": "0", "url": url, "lineNumber": 0, "columnNumber": 0}]}
            }),
        );
    }
    for error in errors {
        let seq = {
            let st = session.page_state(id);
            st.exception_seq += 1;
            st.exception_seq
        };
        session.emit_event(
            "Runtime.exceptionThrown",
            json!({
                "timestamp": epoch_millis(),
                "exceptionDetails": exception_details(seq, &error, ctx, &url),
            }),
        );
    }
    for (name, payload) in bindings {
        session.emit_event(
            "Runtime.bindingCalled",
            json!({"name": name, "payload": payload, "executionContextId": ctx}),
        );
    }
    for d in dialogs {
        session.page_state(id).open_dialog = Some(d.clone());
        session.emit_event(
            "Page.javascriptDialogOpening",
            json!({
                "url": url,
                "message": d.message,
                "type": d.kind,
                "hasBrowserHandler": false,
                "defaultPrompt": d.default_prompt,
            }),
        );
    }
}

/// CDP `ExceptionDetails` for an uncaught error message.
pub(super) fn exception_details(id: u64, message: &str, ctx: u64, url: &str) -> Value {
    json!({
        "exceptionId": id,
        "text": "Uncaught",
        "lineNumber": 0,
        "columnNumber": 0,
        "url": url,
        "executionContextId": ctx,
        "exception": {
            "type": "object",
            "subtype": "error",
            "className": "Error",
            "description": message,
        }
    })
}

pub(super) async fn runtime_add_binding(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    // A missing or null parameter is absent; a present one must have its declared type.
    let name = params["name"].as_str().map(str::to_string);
    let ctx_id_value = params.get("executionContextId").filter(|v| !v.is_null());
    let ctx_name_value = params.get("executionContextName").filter(|v| !v.is_null());
    let well_typed = name.is_some()
        && ctx_id_value.is_none_or(|v| v.is_i64() || v.is_u64())
        && ctx_name_value.is_none_or(|v| v.is_string());
    let id = target_id(session)?;
    let (main, live) = {
        let st = session.page_state(id);
        (st.main_context, st.contexts.clone())
    };
    let ctx_id = ctx_id_value.and_then(Value::as_u64);
    let ctx_name = ctx_name_value.and_then(Value::as_str).map(str::to_string);
    let has_id = ctx_id_value.is_some();
    let has_name = ctx_name_value.is_some();
    // A id that is not a u64 (a negative one, say) is no context: `None` never names the main one.
    let ctx_is_main = ctx_id.is_some() && ctx_id == main;
    let ctx_found = ctx_is_main || ctx_id.is_some_and(|i| live.iter().any(|(c, _, _)| *c == i));
    let name_is_main = ctx_name.as_deref() == Some("");
    let name_str = name.clone().unwrap_or_default();
    let already = session.engine.lock().await.binding_in_main(id, &name_str);
    let code = crate::html_extract::algebra::binding_add_decision(
        well_typed,
        has_id,
        ctx_found,
        ctx_is_main,
        has_name,
        name_is_main,
        already,
    );
    match code {
        2 => return Err((-32602, "Invalid parameters".to_string())),
        3 => {
            return Err((
                -32602,
                "executionContextName is mutually exclusive with executionContextId".to_string(),
            ))
        }
        4 => {
            return Err((
                -32602,
                "Cannot find execution context with given executionContextId".to_string(),
            ))
        }
        _ => {}
    }
    // The scope's reach (`visible`) and the live contexts other than the main one it reaches.
    let other_than_main = |c: &(u64, String, String)| Some(c.0) != main;
    let reaches_main = if has_id {
        ctx_is_main
    } else if has_name {
        name_is_main
    } else {
        true
    };
    let keeps_main = !has_id && (!has_name || name_is_main);
    let other = if has_id {
        ctx_found && !ctx_is_main
    } else if has_name {
        live.iter()
            .any(|c| other_than_main(c) && Some(c.2.as_str()) == ctx_name.as_deref())
    } else {
        live.iter().any(other_than_main)
    };
    session.engine.lock().await.add_binding_accepted(
        id,
        &name_str,
        reaches_main,
        other,
        keeps_main,
        code == 0,
    );
    Ok(empty())
}

pub(super) async fn runtime_remove_binding(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let name = params["name"]
        .as_str()
        .ok_or((-32602, "missing name".to_string()))?
        .to_string();
    let id = target_id(session)?;
    session.engine.lock().await.remove_binding(id, &name);
    Ok(empty())
}
