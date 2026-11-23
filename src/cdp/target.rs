//! Targets, browser contexts, windows and permissions.
//!
//! A target is a page (`Target.createTarget`); each belongs to a browser context that owns its
//! cookie jar, permissions and download behavior. Targets are announced and retired with
//! `Target.targetCreated` / `targetInfoChanged` / `targetDestroyed` (to clients that enabled
//! discovery) and `attachedToTarget` / `detachedFromTarget` (flatten-mode sessions).

use super::*;

type R = Result<Value, (i64, String)>;

fn bad(msg: &str) -> (i64, String) {
    (-32602, msg.to_string())
}

/// What the connection knows about one page target.
#[derive(Clone, Default)]
pub(super) struct TargetMeta {
    pub context: String,
    /// Last `(url, title)` announced in a `targetInfoChanged` / `targetCreated`.
    pub announced: (String, String),
}

#[derive(Clone, Copy)]
pub(super) struct WindowBounds {
    pub left: i64,
    pub top: i64,
    pub width: i64,
    pub height: i64,
}

const PERMISSIONS: &[&str] = &[
    "accessibilityEvents",
    "audioCapture",
    "backgroundSync",
    "backgroundFetch",
    "capturedSurfaceControl",
    "clipboardReadWrite",
    "clipboardSanitizedWrite",
    "displayCapture",
    "durableStorage",
    "flash",
    "geolocation",
    "idleDetection",
    "localFonts",
    "midi",
    "midiSysex",
    "nfc",
    "notifications",
    "paymentHandler",
    "periodicBackgroundSync",
    "protectedMediaIdentifier",
    "sensors",
    "storageAccess",
    "speakerSelection",
    "topLevelStorageAccess",
    "videoCapture",
    "videoCapturePanTiltZoom",
    "wakeLockScreen",
    "wakeLockSystem",
    "webAppInstallation",
    "windowManagement",
];

/// `Target.TargetInfo` for page `id`, with its live URL and title.
/// The page a target id names: a page id, or a tab id (`tab-<page>`).
pub(super) fn page_of_target(tid: &str) -> Option<u64> {
    tid.strip_prefix("tab-").unwrap_or(tid).parse().ok()
}

/// The `tab` target that wraps page `id` (Chrome's target model since the tab became its own target).
pub(super) async fn tab_info(session: &Session, id: u64) -> Value {
    let mut v = target_info(session, id).await;
    v["targetId"] = json!(format!("tab-{id}"));
    v["type"] = json!("tab");
    v["attached"] = json!(session.attached.has(&format!("tab-{id}")));
    v
}

pub(super) async fn target_info(session: &Session, id: u64) -> Value {
    let (url, title) = {
        let engine = session.engine.lock().await;
        (
            engine.page_url(id).unwrap_or("about:blank").to_string(),
            engine
                .with_document(id, |d| d.title.clone())
                .unwrap_or_default(),
        )
    };
    json!({
        "targetId": id.to_string(),
        "type": "page",
        "title": title,
        "url": url,
        "attached": session.attached.has(&id.to_string()),
        "canAccessOpener": false,
        "browserContextId": session.context_of(id),
    })
}

/// Announce page `id` to a client that attaches (`attachedToTarget`), once. `waiting` marks a
/// target held at its start (`waitForDebuggerOnStart`) until `Runtime.runIfWaitingForDebugger`.
pub(super) async fn emit_attached(session: &mut Session, target_id: &str, waiting: bool) {
    // Idempotent: Playwright asserts target uniqueness ("Duplicate target") if
    // attachedToTarget fires twice for the same id.
    if session.attached.has(&target_id.to_string()) {
        return;
    }
    session.attached.mark(target_id.to_string());
    session.detached.remove(target_id);
    let info = match target_id.parse::<u64>() {
        Ok(id) => target_info(session, id).await,
        Err(_) => json!({"targetId": target_id, "type": "page"}),
    };
    session.emit_event(
        "Target.attachedToTarget",
        json!({
            "sessionId": session_id_for(target_id),
            "targetInfo": info,
            "waitingForDebugger": waiting
        }),
    );
}

fn known_target(session: &Session, params: &Value) -> Result<u64, (i64, String)> {
    let tid = params["targetId"]
        .as_str()
        .ok_or_else(|| bad("missing targetId"))?;
    let id = page_of_target(tid).ok_or_else(|| bad("No target with given id found"))?;
    session
        .targets
        .contains_key(&id)
        .then_some(id)
        .ok_or_else(|| bad("No target with given id found"))
}

/// Make the connection know every open page (ones another connection or `/json/new` opened), as Chrome's browser target does.
async fn adopt_open_pages(session: &mut Session) {
    let open = session.engine.lock().await.page_ids();
    for id in open {
        session.targets.entry(id).or_insert_with(|| TargetMeta {
            context: "default".into(),
            ..Default::default()
        });
    }
}

pub(super) async fn set_discover_targets(session: &mut Session, params: &Value) -> R {
    let discover = params["discover"].as_bool().unwrap_or(true);
    session.discover = discover;
    if discover {
        session.enabled_domains.mark("Target".into());
        adopt_open_pages(session).await;
        // the browser target comes first, as in Chromium (Puppeteer's `browser.target()` is built from it)
        session.emit_event(
            "Target.targetCreated",
            json!({"targetInfo": browser_target_info()}),
        );
        let ids: Vec<u64> = session.targets.keys().copied().collect();
        for id in ids {
            let info = target_info(session, id).await;
            session.emit_event("Target.targetCreated", json!({"targetInfo": info}));
        }
    }
    Ok(empty())
}

/// Whether an auto-attach `filter` excludes `page` targets (`{"exclude": true, "type": "page"}`).
fn excludes_page(filter: &Value) -> bool {
    filter.as_array().is_some_and(|rules| {
        rules
            .iter()
            .any(|r| r["exclude"].as_bool() == Some(true) && r["type"].as_str() == Some("page"))
    })
}

/// Announce page `id` as its `tab` target on a browser-level auto-attach that excludes pages:
/// `targetId` `tab-<id>`, session `WFS-tab-<id>`. The page itself is attached later, under the tab.
pub(super) async fn emit_tab_attached(session: &mut Session, id: u64, waiting: bool) {
    let key = format!("tab-{id}");
    if session.attached.has(&key) {
        return;
    }
    session.attached.mark(key.clone());
    session.detached.remove(&key);
    let info = tab_info(session, id).await;
    session.emit_event(
        "Target.attachedToTarget",
        json!({
            "sessionId": session_id_for(&key),
            "targetInfo": info,
            "waitingForDebugger": waiting
        }),
    );
}

pub(super) async fn set_auto_attach(session: &mut Session, params: &Value) -> R {
    if let Some(tab_session) = session.via_tab.clone() {
        // on a tab's session: attach the page the tab wraps, as a child of that session
        let page = tab_session
            .trim_start_matches("WFS-tab-")
            .parse::<u64>()
            .ok();
        if let (Some(id), true) = (page, params["autoAttach"].as_bool().unwrap_or(true)) {
            let waiting = params["waitForDebuggerOnStart"].as_bool().unwrap_or(false);
            let tid = id.to_string();
            // always announced: a tab's own client (chromedriver) waits for its page even when another client of the same
            // connection already attached it
            session.attached.mark(tid.clone());
            session.detached.remove(&tid);
            let info = target_info(session, id).await;
            if waiting {
                session.page_state(id).held_start = None;
            }
            let msg = json!({
                "sessionId": session_id_for(&tid),
                "targetInfo": info,
                "waitingForDebugger": waiting
            });
            session.emit_event_in(Some(&tab_session), "Target.attachedToTarget", msg);
        }
        return Ok(empty());
    }
    session.auto_attach = params["autoAttach"].as_bool().unwrap_or(true);
    session.wait_for_debugger = params["waitForDebuggerOnStart"].as_bool().unwrap_or(false);
    session.auto_attach_tabs = session.auto_attach && excludes_page(&params["filter"]);
    session.enabled_domains.mark("Target".into());
    if session.auto_attach_tabs {
        adopt_open_pages(session).await;
        let ids: Vec<u64> = session.targets.keys().copied().collect();
        for id in ids {
            emit_tab_attached(session, id, false).await;
        }
    } else if session.auto_attach {
        adopt_open_pages(session).await;
        let ids: Vec<u64> = session.targets.keys().copied().collect();
        for id in ids {
            emit_attached(session, &id.to_string(), false).await;
        }
        if let Some(tid) = session.target_id.clone() {
            emit_attached(session, &tid, false).await;
        }
    }
    Ok(empty())
}

pub(super) async fn target_create(session: &mut Session, params: Value) -> R {
    let url = params["url"].as_str().unwrap_or("about:blank").to_string();
    let context = params["browserContextId"]
        .as_str()
        .unwrap_or("default")
        .to_string();
    if !session.contexts.contains_key(&context) {
        return Err(bad("Failed to find browser context with id"));
    }
    let id = session.engine.lock().await.new_page("about:blank");
    session.engine.lock().await.set_partition(id, &context);
    let target_id = id.to_string();
    session.target_context.insert(id, context.clone());
    session.targets.insert(
        id,
        TargetMeta {
            context,
            ..Default::default()
        },
    );
    session.target_id = Some(target_id.clone());
    if let (Some(w), Some(h)) = (params["width"].as_i64(), params["height"].as_i64()) {
        if w > 0 && h > 0 {
            let st = session.page_state(id);
            st.viewport_width = w;
            st.viewport_height = h;
        }
    }
    domains::set_front(session, Some(id)).await;
    if session.discover {
        let info = target_info(session, id).await;
        session.emit_event("Target.targetCreated", json!({"targetInfo": info}));
    }
    // A target attached with `waitForDebuggerOnStart` starts held: it is announced with
    // `waitingForDebugger`, and its url is not loaded until `Runtime.runIfWaitingForDebugger`.
    let paused = held::start_paused(session.auto_attach, session.wait_for_debugger, true);
    if paused {
        session.page_state(id).held_start = Some(url.clone());
    }
    if session.auto_attach_tabs {
        emit_tab_attached(session, id, paused).await;
    } else if session.auto_attach {
        emit_attached(session, &target_id, paused).await;
    }
    if paused {
        return Ok(json!({ "targetId": target_id }));
    }
    if !url.is_empty() && url != "about:blank" {
        // the initial navigation happens after the target exists, with its events
        page_navigate(session, json!({"url": url})).await?;
    } else {
        session
            .engine
            .lock()
            .await
            .set_page_html(
                id,
                "<!doctype html><html><head></head><body></body></html>",
                "about:blank",
            )
            .map_err(|e| (-32000, e))?;
    }
    push_env(session, id).await;
    announce_info_change(session, id).await;
    Ok(json!({ "targetId": target_id }))
}

/// Emit `Target.targetInfoChanged` when the page's URL or title changed since the last
/// announcement (to discoverers only).
pub(super) async fn announce_info_change(session: &mut Session, id: u64) {
    let info = target_info(session, id).await;
    let now = (
        info["url"].as_str().unwrap_or("").to_string(),
        info["title"].as_str().unwrap_or("").to_string(),
    );
    let Some(meta) = session.targets.get_mut(&id) else {
        return;
    };
    if meta.announced == now {
        return;
    }
    let first = meta.announced == (String::new(), String::new());
    meta.announced = now;
    if session.discover && !first {
        session.emit_event("Target.targetInfoChanged", json!({"targetInfo": info}));
    }
}

pub(super) async fn retire_target(session: &mut Session, id: u64) {
    let tid = id.to_string();
    // the page's execution contexts die with it
    let contexts = session
        .pages
        .remove(&id)
        .map(|st| st.contexts)
        .unwrap_or_default();
    for (ctx_id, unique, _) in contexts {
        session.emit_event_for(
            Some(&tid),
            "Runtime.executionContextDestroyed",
            json!({"executionContextId": ctx_id, "executionContextUniqueId": unique}),
        );
    }
    session.engine.lock().await.close_page(id);
    session.nodes.forget_page(id);
    let tab = format!("tab-{id}");
    if session.attached.has(&tab) {
        session.attached.remove(&tab);
        session.emit_event(
            "Target.detachedFromTarget",
            json!({"sessionId": session_id_for(&tab), "targetId": tab}),
        );
    }
    if session.attached.has(&tid) {
        session.attached.remove(&tid);
        session.emit_event(
            "Target.detachedFromTarget",
            json!({"sessionId": session_id_for(&tid), "targetId": tid}),
        );
    }
    session.targets.remove(&id);
    session.target_context.remove(&id);
    session.windows.remove(&id);
    if session.target_id.as_deref() == Some(&tid) {
        session.target_id = None;
    }
    // The closed page leaves the front: the most recently created surviving target takes it.
    // The closed page is not refocused (its state is gone and must not be recreated).
    if session.active_target.as_deref() == Some(&tid) {
        session.active_target = None;
        if let Some(&next) = session.targets.keys().next_back() {
            domains::set_front(session, Some(next)).await;
        }
    }
    session.emit_event("Target.targetDestroyed", json!({"targetId": tid}));
}

pub(super) async fn target_close(session: &mut Session, params: Value) -> R {
    let id = match params["targetId"].as_str() {
        Some(t) => page_of_target(t).ok_or_else(|| bad("No target with given id found"))?,
        None => target_id(session)?,
    };
    // pages created directly in the engine (library embedding) are closable too
    if !session.targets.contains_key(&id) && session.engine.lock().await.page_url(id).is_none() {
        return Err(bad("No target with given id found"));
    }
    retire_target(session, id).await;
    Ok(json!({ "success": true }))
}

pub(super) async fn target_get_targets(session: &mut Session, params: &Value) -> R {
    // The browser target lists every page, including ones another connection (or `/json/new`) opened.
    adopt_open_pages(session).await;
    let ids: Vec<u64> = session.targets.keys().copied().collect();
    // `filter`: the first entry that matches a target's type decides; the default hides browser and tab targets.
    let default_filter =
        json!([{"type": "browser", "exclude": true}, {"type": "tab", "exclude": true}, {}]);
    let filter = params
        .get("filter")
        .filter(|f| f.is_array())
        .unwrap_or(&default_filter);
    let decide = |ty: &str| -> bool {
        for rule in filter.as_array().into_iter().flatten() {
            let matches = rule["type"].as_str().map_or(true, |t| t == ty);
            if matches {
                return !rule["exclude"].as_bool().unwrap_or(false);
            }
        }
        false
    };
    let mut infos = Vec::new();
    for id in ids {
        if decide("page") {
            infos.push(target_info(session, id).await);
        }
        if decide("tab") {
            infos.push(tab_info(session, id).await);
        }
    }
    Ok(json!({ "targetInfos": infos }))
}

pub(super) async fn target_get_info(session: &mut Session, params: &Value) -> R {
    let own = session
        .caller_session
        .as_deref()
        .and_then(target_of_session_id)
        .and_then(|t| t.parse::<u64>().ok());
    let Some(tid) = params["targetId"].as_str() else {
        if let Some(id) = own {
            return Ok(
                json!({"targetInfo": if session.via_tab.is_some() { tab_info(session, id).await } else { target_info(session, id).await }}),
            );
        }
        return Ok(json!({"targetInfo": {
            "targetId": "browser", "type": "browser", "title": "", "url": "",
            "attached": true, "canAccessOpener": false
        }}));
    };
    let id = page_of_target(tid).filter(|i| session.targets.contains_key(i));
    match id {
        Some(id) if tid.starts_with("tab-") => {
            Ok(json!({"targetInfo": tab_info(session, id).await}))
        }
        Some(id) => Ok(json!({"targetInfo": target_info(session, id).await})),
        None => Err(bad("No target with given id found")),
    }
}

pub(super) async fn target_activate(session: &mut Session, params: &Value) -> R {
    let id = known_target(session, params)?;
    domains::set_front(session, Some(id)).await;
    Ok(empty())
}

/// The browser itself as a target.
fn browser_target_info() -> Value {
    json!({
        "targetId": "browser",
        "type": "browser",
        "title": "",
        "url": "",
        "attached": true,
        "canAccessOpener": false
    })
}

pub(super) async fn target_attach(session: &mut Session, params: &Value) -> R {
    if params["targetId"].as_str() == Some("browser") {
        session.browser_attached = true;
        let caller = session.caller_session.clone();
        session.emit_event_in(
            caller.as_deref(),
            "Target.attachedToTarget",
            json!({"sessionId": super::extras::BROWSER_SESSION, "targetInfo": browser_target_info(), "waitingForDebugger": false}),
        );
        return Ok(json!({"sessionId": super::extras::BROWSER_SESSION}));
    }
    let id = known_target(session, params)?;
    if params["targetId"]
        .as_str()
        .is_some_and(|t| t.starts_with("tab-"))
    {
        // a tab target: its own session, whose auto-attach hands out the page it wraps
        let tab = format!("tab-{id}");
        if !session.attached.has(&tab) {
            session.attached.mark(tab.clone());
        }
        let info = tab_info(session, id).await;
        session.emit_event(
            "Target.attachedToTarget",
            json!({"sessionId": session_id_for(&tab), "targetInfo": info, "waitingForDebugger": false}),
        );
        return Ok(json!({ "sessionId": session_id_for(&tab) }));
    }
    let tid = id.to_string();
    if session.attached.has(&tid) && !session.used_sessions.contains(&session_id_for(&tid)) {
        // announced by auto-attach but never addressed: the client adopts that session
        return Ok(json!({ "sessionId": session_id_for(&tid) }));
    }
    if session.attached.has(&tid) {
        // another client session on a page that has one (Playwright's `newCDPSession`): a session of its own, which
        // can be detached without detaching the page's
        let n = session
            .extra_sessions
            .iter()
            .filter(|s| target_of_session_id(s).as_deref() == Some(&tid))
            .count()
            + 1;
        let sid = format!("{}-x{n}", session_id_for(&tid));
        session.extra_sessions.insert(sid.clone());
        let info = target_info(session, id).await;
        let caller = session.caller_session.clone();
        session.emit_event_in(
            caller.as_deref(),
            "Target.attachedToTarget",
            json!({"sessionId": sid, "targetInfo": info, "waitingForDebugger": false}),
        );
        return Ok(json!({ "sessionId": sid }));
    }
    emit_attached(session, &tid, false).await;
    Ok(json!({ "sessionId": session_id_for(&tid) }))
}

pub(super) fn target_detach(session: &mut Session, params: &Value) -> R {
    let sid = params["sessionId"]
        .as_str()
        .ok_or_else(|| bad("missing sessionId"))?;
    if sid == super::extras::BROWSER_SESSION {
        return Ok(empty());
    }
    if session.extra_sessions.remove(sid) {
        let tid = target_of_session_id(sid).unwrap_or_default();
        let caller = session.caller_session.clone();
        session.emit_event_in(
            caller.as_deref(),
            "Target.detachedFromTarget",
            json!({"sessionId": sid, "targetId": tid}),
        );
        return Ok(empty());
    }
    let tid = target_of_session_id(sid)
        .filter(|t| session.attached.has(t))
        .ok_or_else(|| (-32602, "Session with given id not found.".to_string()))?;
    session.attached.remove(&tid);
    session.detached.insert(tid.clone());
    session.emit_event(
        "Target.detachedFromTarget",
        json!({"sessionId": session_id_for(&tid), "targetId": tid}),
    );
    Ok(empty())
}

pub(super) fn create_browser_context(session: &mut Session, params: &Value) -> R {
    if params["proxyServer"]
        .as_str()
        .is_some_and(|p| !p.is_empty())
    {
        return Err((
            -32000,
            "proxyServer is not supported by webfold's CDP subset".to_string(),
        ));
    }
    session.context_seq += 1;
    let id = format!("wf-context-{}", session.context_seq);
    session
        .contexts
        .insert(id.clone(), BrowserContext::default());
    Ok(json!({ "browserContextId": id }))
}

pub(super) fn get_browser_contexts(session: &Session) -> R {
    let mut ids: Vec<&String> = session
        .contexts
        .keys()
        .filter(|k| *k != "default")
        .collect();
    ids.sort();
    Ok(json!({ "browserContextIds": ids }))
}

pub(super) async fn dispose_browser_context(session: &mut Session, params: &Value) -> R {
    let ctx = params["browserContextId"]
        .as_str()
        .ok_or_else(|| bad("missing browserContextId"))?
        .to_string();
    if ctx == "default" || !session.contexts.contains_key(&ctx) {
        return Err(bad("Failed to find context with id"));
    }
    let ids: Vec<u64> = session
        .targets
        .iter()
        .filter(|(_, m)| m.context == ctx)
        .map(|(id, _)| *id)
        .collect();
    for id in ids {
        retire_target(session, id).await;
    }
    session.contexts.remove(&ctx);
    Ok(empty())
}

pub(super) async fn browser_close(session: &mut Session) -> R {
    let ids: Vec<u64> = session.targets.keys().copied().collect();
    for id in ids {
        retire_target(session, id).await;
    }
    session.closing = true;
    Ok(empty())
}

// ───────────────────────────────── windows ─────────────────────────────────

fn window_id_for(session: &Session, params: &Value) -> Result<u64, (i64, String)> {
    match params["targetId"].as_str() {
        Some(t) => {
            let id = page_of_target(t).filter(|i| {
                session.targets.contains_key(i)
                    || session.target_id.as_deref() == Some(&i.to_string())
            });
            id.ok_or_else(|| bad("No target with given id found"))
        }
        None => target_id(session),
    }
}

fn bounds_json(b: WindowBounds, state: &str) -> Value {
    json!({"left": b.left, "top": b.top, "width": b.width, "height": b.height, "windowState": state})
}

pub(super) fn get_window_for_target(session: &mut Session, params: &Value) -> R {
    let id = window_id_for(session, params)?;
    let (vw, vh) = viewport_size(session, id);
    let b = *session.windows.entry(id).or_insert(WindowBounds {
        left: 0,
        top: 0,
        width: vw,
        height: vh,
    });
    Ok(json!({"windowId": id, "bounds": bounds_json(b, "normal")}))
}

pub(super) fn get_window_bounds(session: &mut Session, params: &Value) -> R {
    let id = params["windowId"]
        .as_u64()
        .filter(|i| session.targets.contains_key(i))
        .ok_or((-32001, "Browser window not found".to_string()))?;
    get_window_for_target(session, &json!({"targetId": id.to_string()}))
        .map(|v| json!({"bounds": v["bounds"]}))
}

pub(super) async fn set_window_bounds(session: &mut Session, params: &Value) -> R {
    let id = params["windowId"]
        .as_u64()
        .filter(|i| session.targets.contains_key(i))
        .ok_or((-32001, "Browser window not found".to_string()))?;
    let b = params
        .get("bounds")
        .filter(|b| b.is_object())
        .ok_or_else(|| bad("missing bounds"))?;
    if let Some(s) = b["windowState"].as_str() {
        if !matches!(s, "normal" | "minimized" | "maximized" | "fullscreen") {
            return Err(bad("Invalid windowState"));
        }
    }
    let (vw, vh) = viewport_size(session, id);
    let cur = *session.windows.entry(id).or_insert(WindowBounds {
        left: 0,
        top: 0,
        width: vw,
        height: vh,
    });
    let pick = |k: &str, d: i64| b[k].as_i64().unwrap_or(d);
    let next = WindowBounds {
        left: pick("left", cur.left),
        top: pick("top", cur.top),
        width: pick("width", cur.width),
        height: pick("height", cur.height),
    };
    if next.width <= 0 || next.height <= 0 {
        return Err(bad("Window width and height must be positive"));
    }
    session.windows.insert(id, next);
    // the window's inner size is the page viewport
    let st = session.page_state(id);
    st.viewport_width = next.width;
    st.viewport_height = next.height;
    push_env(session, id).await;
    Ok(empty())
}

// ──────────────────────────────── permissions ────────────────────────────────

fn context_param(session: &Session, params: &Value) -> Result<String, (i64, String)> {
    let c = params["browserContextId"]
        .as_str()
        .unwrap_or("default")
        .to_string();
    session
        .contexts
        .contains_key(&c)
        .then_some(c)
        .ok_or_else(|| bad("Failed to find browser context with id"))
}

pub(super) async fn refresh_context_pages(session: &mut Session, ctx: &str) {
    let ids: Vec<u64> = session
        .targets
        .iter()
        .filter(|(_, m)| m.context == ctx)
        .map(|(id, _)| *id)
        .collect();
    for id in ids {
        push_env(session, id).await;
    }
}

pub(super) async fn grant_permissions(session: &mut Session, params: &Value) -> R {
    let perms: Vec<String> = params["permissions"]
        .as_array()
        .ok_or_else(|| bad("missing permissions"))?
        .iter()
        .filter_map(|p| p.as_str().map(ToString::to_string))
        .collect();
    for p in &perms {
        if !PERMISSIONS.contains(&p.as_str()) {
            return Err(bad(&format!("Unknown permission type: {p}")));
        }
    }
    let ctx = context_param(session, params)?;
    let origin = params["origin"]
        .as_str()
        .filter(|o| !o.is_empty())
        .map_or_else(|| "*".to_string(), ToString::to_string);
    if let Some(c) = session.contexts.get_mut(&ctx) {
        let entry = c.permissions.entry(origin).or_default();
        for p in perms {
            entry.retain(|e| *e != format!("!{p}"));
            if !entry.contains(&p) {
                entry.push(p);
            }
        }
    }
    refresh_context_pages(session, &ctx).await;
    Ok(empty())
}

pub(super) async fn reset_permissions(session: &mut Session, params: &Value) -> R {
    let ctx = context_param(session, params)?;
    if let Some(c) = session.contexts.get_mut(&ctx) {
        c.permissions.clear();
    }
    refresh_context_pages(session, &ctx).await;
    Ok(empty())
}
