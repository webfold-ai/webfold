//! Handlers of the held domains: per-page `Page` and `Runtime` enables, `Log`, `Performance`,
//! `Audits`, focus emulation, the cache switch, the download behavior, and
//! `Runtime.runIfWaitingForDebugger`. Each decision is taken by a `held` wrapper, which calls a
//! kernel proved against `MoliSpec.HeldCdp`.

use super::held;
use super::*;

type R = Result<Value, (i64, String)>;

/// The `Log.LogEntry` sources, by CDP code (`held::is_log_source` takes the same codes).
const LOG_SOURCES: [&str; 13] = [
    "xml",
    "javascript",
    "network",
    "storage",
    "appcache",
    "rendering",
    "security",
    "deprecation",
    "worker",
    "violation",
    "intervention",
    "recommendation",
    "other",
];

/// The `Performance.getMetrics` names, in the order they are reported.
const METRICS: [&str; 13] = [
    "Timestamp",
    "Documents",
    "Frames",
    "JSEventListeners",
    "Nodes",
    "LayoutCount",
    "RecalcStyleCount",
    "LayoutDuration",
    "RecalcStyleDuration",
    "ScriptDuration",
    "TaskDuration",
    "JSHeapUsedSize",
    "JSHeapTotalSize",
];

/// The page a flatten-mode command addresses, when it addresses one.
fn page_of(session: &Session) -> Option<u64> {
    session.target_id.as_deref()?.parse::<u64>().ok()
}

/// Record a domain enable for the page the command addresses. `Page` and `Runtime` enables are
/// per page: they gate that page's events, and no other page's (`held::Delivery`).
pub(super) fn set_page_domain(session: &mut Session, domain: &str, on: bool) {
    session.enabled_domains.put(domain.to_string(), on);
    if let Some(id) = page_of(session) {
        let st = session.page_state(id);
        match domain {
            "Page" => st.page_enabled = on,
            "Runtime" => st.runtime_enabled = on,
            _ => {}
        }
    }
}

/// `Page.enable` / `Page.disable`.
pub(super) fn page_domain(session: &mut Session, on: bool) -> R {
    set_page_domain(session, "Page", on);
    Ok(empty())
}

/// `Log.enable` / `Log.disable`. Enabling streams the stored entries once for this enabled
/// period (`held::Stream::enable`); later entries are sent as they arrive.
pub(super) fn log_domain(session: &mut Session, on: bool) -> R {
    let Some(id) = page_of(session) else {
        return Ok(empty());
    };
    if !on {
        session.page_state(id).log.disable();
        return Ok(empty());
    }
    let (replay, stored) = {
        let st = session.page_state(id);
        let replay = st.log.enable();
        (
            replay,
            st.log.buffer.iter().cloned().collect::<Vec<Value>>(),
        )
    };
    if replay {
        for entry in stored {
            session.emit_event("Log.entryAdded", json!({ "entry": entry }));
        }
    }
    Ok(empty())
}

/// Store one engine log entry of CDP source `source` for page `id`, and send it while `Log` is
/// enabled. Console API calls and uncaught exceptions are not entries: they are `Runtime`
/// events (`held::is_log_source` is false for them).
pub(super) fn log_entry(
    session: &mut Session,
    id: u64,
    source: u8,
    level: &str,
    text: &str,
    url: &str,
) {
    if !held::is_log_source(source) {
        return;
    }
    let Some(name) = LOG_SOURCES.get(usize::from(source)) else {
        return;
    };
    let entry = json!({
        "source": name,
        "level": level,
        "text": text,
        "timestamp": super::lifecycle::epoch_millis(),
        "url": url,
    });
    if session.page_state(id).log.add(entry.clone()) {
        session.emit_event_for(
            Some(&id.to_string()),
            "Log.entryAdded",
            json!({ "entry": entry }),
        );
    }
}

/// `Performance.enable` / `Performance.disable`.
pub(super) fn performance_domain(session: &mut Session, on: bool) -> R {
    if let Some(id) = page_of(session) {
        let st = session.page_state(id);
        st.performance_enabled = on;
        // The page's main frame exists while the counters run.
        if on {
            st.perf.frames = st.perf.frames.max(1);
        }
    }
    Ok(empty())
}

/// Count `inc` on a `Performance` counter of page `id`, while the domain is enabled.
pub(super) fn perf_bump(
    session: &mut Session,
    id: u64,
    pick: fn(&mut held::Perf) -> &mut u64,
    inc: u64,
) {
    let st = session.page_state(id);
    let enabled = st.performance_enabled;
    let slot = pick(&mut st.perf);
    *slot = held::Perf::bump(enabled, *slot, inc);
}

/// Account the time one command took to the `Performance` counters of the page it addressed
/// (`page`, from the command's page `sessionId`; a browser-scoped command has none and is not
/// charged to any page): its task time always, and its script, style, or layout time by method.
/// A page the command closed is not charged (its state is not recreated).
pub(super) fn account_command(session: &mut Session, page: Option<u64>, method: &str, us: u64) {
    super::extras::trace_command(session, method, us);
    let Some(id) = page.filter(|id| session.pages.contains_key(id)) else {
        return;
    };
    perf_bump(session, id, |p| &mut p.task_us, us);
    match method {
        "Runtime.evaluate" | "Runtime.callFunctionOn" => {
            perf_bump(session, id, |p| &mut p.script_us, us);
        }
        "CSS.getComputedStyleForNode" | "CSS.getMatchedStylesForNode" => {
            perf_bump(session, id, |p| &mut p.recalc_style_count, 1);
            perf_bump(session, id, |p| &mut p.recalc_style_us, us);
        }
        "Page.getLayoutMetrics"
        | "DOM.getBoxModel"
        | "DOM.getContentQuads"
        | "DOM.getNodeForLocation"
        | "Page.captureScreenshot"
        | "Page.printToPDF" => {
            perf_bump(session, id, |p| &mut p.layout_count, 1);
            perf_bump(session, id, |p| &mut p.layout_us, us);
        }
        _ => {}
    }
}

/// Mixed content of the document page `id` has just loaded: each `http` subresource of an
/// `https` page is an `Audits` MixedContentIssue (upgraded or blocked, `held::mixed_content_status`)
/// and a `Log` entry from the `security` source.
pub(super) async fn audit_document(session: &mut Session, id: u64, url: &str) {
    // a document without a doctype is laid out in quirks mode
    let quirks = session
        .engine
        .lock()
        .await
        .with_document(id, |d| !d.has_doctype)
        .unwrap_or(false);
    if quirks && url.starts_with("http") {
        let node = session.nodes.id_for(id, NodeRef::Document);
        audit_issue(
            session,
            id,
            json!({
                "code": "QuirksModeIssue",
                "details": {"quirksModeIssueDetails": {
                    "isLimitedQuirksMode": false,
                    "documentNodeId": node,
                    "url": url,
                    "frameId": id.to_string(),
                    "loaderId": format!("wfl-{id}-1"),
                }}
            }),
        );
    }
    if !url.starts_with("https://") {
        return;
    }
    let subresources: Vec<(String, String)> = {
        let engine = session.engine.lock().await;
        engine
            .with_document(id, |doc| {
                doc.elements
                    .iter()
                    .filter_map(|e| {
                        let tag = e.tag_name.to_ascii_lowercase();
                        let attr = match tag.as_str() {
                            "img" | "audio" | "video" | "source" | "track" | "script"
                            | "iframe" | "embed" => "src",
                            "object" => "data",
                            "link" if e.attr("rel").is_some_and(|r| r.contains("stylesheet")) => {
                                "href"
                            }
                            _ => return None,
                        };
                        e.attr(attr).map(|src| (tag.clone(), src.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    for (tag, src) in subresources {
        if !src.starts_with("http://") {
            continue;
        }
        let host = held::url_host(&src).to_string();
        let upgradeable = matches!(tag.as_str(), "img" | "audio" | "video" | "source" | "track");
        let host_is_ip = host.parse::<std::net::IpAddr>().is_ok();
        let trustworthy = held::is_loopback(&host);
        let Some(upgraded) =
            held::mixed_content_status(true, trustworthy, false, upgradeable, host_is_ip)
        else {
            continue;
        };
        let status = if upgraded {
            "MixedContentAutomaticallyUpgraded"
        } else {
            "MixedContentBlocked"
        };
        let resource_type = match tag.as_str() {
            "img" => "Image",
            "audio" | "video" | "source" | "track" => "Media",
            "script" => "Script",
            "link" => "Stylesheet",
            _ => "Other",
        };
        audit_issue(
            session,
            id,
            json!({
                "code": "MixedContentIssue",
                "details": {
                    "mixedContentIssueDetails": {
                        "resolutionStatus": status,
                        "insecureURL": src,
                        "mainResourceURL": url,
                        "resourceType": resource_type,
                    }
                }
            }),
        );
        log_entry(
            session,
            id,
            6,
            if upgraded { "warning" } else { "error" },
            &format!("Mixed Content: The page at '{url}' was loaded over HTTPS, but requested an insecure resource '{src}'."),
            &src,
        );
    }
}

/// `Performance.getMetrics`: the metrics while the domain is enabled, an empty list otherwise.
pub(super) async fn performance_get_metrics(session: &mut Session) -> R {
    let id = target_id(session)?;
    let enabled = session.page_state(id).performance_enabled;
    if !enabled {
        return Ok(json!({ "metrics": [] }));
    }
    let (nodes, listeners, source_bytes) = session.engine.lock().await.document_size(id);
    let st = session.page_state(id);
    let us = |v: u64| v as f64 / 1_000_000.0;
    let (heap_used, heap_total) = heap_estimate(nodes, listeners, source_bytes);
    // A page always holds one live document (about:blank from creation, then each committed
    // navigation replaces it), and webfold has no subframes, so the live count is one
    // document in one frame. Chrome reports the live count, not a tally of navigations.
    let documents: u64 = 1;
    let frames = st.perf.frames.max(1);
    let values: [f64; 13] = [
        super::lifecycle::monotonic_seconds(),
        documents as f64,
        frames as f64,
        listeners as f64,
        nodes as f64,
        st.perf.layout_count as f64,
        st.perf.recalc_style_count as f64,
        us(st.perf.layout_us),
        us(st.perf.recalc_style_us),
        us(st.perf.script_us),
        us(st.perf.task_us),
        heap_used as f64,
        heap_total as f64,
    ];
    let metrics: Vec<Value> = METRICS
        .iter()
        .zip(values)
        .map(|(name, value)| json!({ "name": name, "value": value }))
        .collect();
    Ok(json!({ "metrics": metrics }))
}

/// An estimate of the heap a document holds, in bytes: a fixed base, a cost per DOM node and per
/// listener, and the source bytes. The total is the used size rounded up to whole mebibytes.
/// webfold's engine has no JavaScript heap to measure, so this is an approximation.
pub(super) fn heap_estimate(nodes: u64, listeners: u64, source_bytes: u64) -> (u64, u64) {
    const BASE: u64 = 64 * 1024;
    const PER_NODE: u64 = 96;
    const PER_LISTENER: u64 = 128;
    const MIB: u64 = 1024 * 1024;
    let used = BASE + nodes * PER_NODE + listeners * PER_LISTENER + source_bytes;
    (used, used.div_ceil(MIB) * MIB)
}

/// `Audits.enable` / `Audits.disable`. Enabling streams the stored issues once for this enabled
/// period, and later issues are sent as they are detected.
pub(super) fn audits_domain(session: &mut Session, on: bool) -> R {
    let Some(id) = page_of(session) else {
        return Ok(empty());
    };
    if !on {
        session.page_state(id).audits.disable();
        return Ok(empty());
    }
    let (replay, stored) = {
        let st = session.page_state(id);
        let replay = st.audits.enable();
        (
            replay,
            st.audits.buffer.iter().cloned().collect::<Vec<Value>>(),
        )
    };
    if replay {
        for issue in stored {
            session.emit_event("Audits.issueAdded", json!({ "issue": issue }));
        }
    }
    Ok(empty())
}

/// Store an issue detected on page `id` (`Audits.issueAdded` while `Audits` is enabled).
pub(super) fn audit_issue(session: &mut Session, id: u64, issue: Value) {
    if session.page_state(id).audits.add(issue.clone()) {
        session.emit_event_for(
            Some(&id.to_string()),
            "Audits.issueAdded",
            json!({ "issue": issue }),
        );
    }
}

/// `Emulation.setFocusEmulationEnabled`. A page with focus emulation has focus whatever the
/// system focus; the change of effective focus is announced to the page as window and element
/// `focus` or `blur` (`held::focus_change`).
pub(super) async fn set_focus_emulation(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let on = params["enabled"]
        .as_bool()
        .ok_or((-32602, "enabled must be a boolean".to_string()))?;
    let front = session.active_target.as_deref() == Some(id.to_string().as_str());
    let was_emulated = session.page_state(id).focus_emulated;
    session.page_state(id).focus_emulated = on;
    refocus(session, id, front, was_emulated).await;
    Ok(empty())
}

/// Make `front` the page that has system focus (`Target.activateTarget`, `Page.bringToFront`,
/// a created or closed target). The pages whose focus changes are told so.
pub(super) async fn set_front(session: &mut Session, front: Option<u64>) {
    let old = session
        .active_target
        .as_deref()
        .and_then(|t| t.parse::<u64>().ok());
    session.active_target = front.map(|id| id.to_string());
    if old == front {
        return;
    }
    if let Some(o) = old {
        let emulated = session.page_state(o).focus_emulated;
        refocus(session, o, true, emulated).await;
    }
    if let Some(n) = front {
        let emulated = session.page_state(n).focus_emulated;
        refocus(session, n, false, emulated).await;
    }
}

/// Announce the focus change of page `id` (from `was_front`, `was_emulated`, to the current
/// state), then record the page's new focus for its own script.
async fn refocus(session: &mut Session, id: u64, was_front: bool, was_emulated: bool) {
    let now_front = session.active_target.as_deref() == Some(id.to_string().as_str());
    let now_emulated = session.page_state(id).focus_emulated;
    let change = held::focus_change(was_front, was_emulated, now_front, now_emulated);
    // The page's focus is recorded first, so the handlers that run see the new state.
    session
        .engine
        .lock()
        .await
        .set_page_focus(id, held::focus_effective(now_front, now_emulated));
    match change {
        1 => dispatch_focus(session, id, "focus").await,
        2 => dispatch_focus(session, id, "blur").await,
        _ => {}
    }
}

/// Announce a focus change to the page: the window's `focus` or `blur`, then the focused
/// element's (`held::focus_change`).
async fn dispatch_focus(session: &mut Session, id: u64, kind: &str) {
    let mut engine = session.engine.lock().await;
    let _ = engine.dispatch_window_focus(id, kind);
    if let Some(element) = engine.focused_element(id) {
        let _ = engine.dispatch_dom_event(id, element, kind, false, Vec::new());
    }
}

/// Whether page `id` has focus: the system focus of the front page, or focus emulation
/// (`held::focus_effective`).
pub(super) fn page_has_focus(session: &mut Session, id: u64) -> bool {
    let front = session.active_target.as_deref() == Some(id.to_string().as_str());
    let emulated = session.page_state(id).focus_emulated;
    held::focus_effective(front, emulated)
}

/// `Network.setCacheDisabled`: the switch for every later request of this page. The engine
/// bypasses the HTTP cache for the page's navigations while it is on.
pub(super) async fn network_set_cache_disabled(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let on = params["cacheDisabled"]
        .as_bool()
        .ok_or((-32602, "cacheDisabled must be a boolean".to_string()))?;
    session.page_state(id).cache_disabled = on;
    session.engine.lock().await.set_page_cache_disabled(id, on);
    Ok(empty())
}

/// A navigation that turned out to be a download commits no document. The page stops loading;
/// the file follows the context's download behavior (`held::download_route`): it is written
/// under the suggested name (`allow`) or the guid (`allowAndName`), or canceled (`deny`,
/// `default`). With `eventsEnabled`, `Browser.downloadWillBegin` and `Browser.downloadProgress`
/// report it: an `inProgress` state, then the terminal state. The navigation answers
/// `net::ERR_ABORTED`.
pub(super) async fn finish_download(
    session: &mut Session,
    id: u64,
    frame_id: &str,
    loader_id: &str,
    download: crate::engine::PendingDownload,
) -> R {
    session.page_state(id).downloads += 1;
    session.emit_nav_event(
        id,
        held::nav::FRAME_STOPPED_LOADING,
        "Page.frameStoppedLoading",
        json!({ "frameId": frame_id }),
    );
    let ctx = session.context_of(id);
    let behavior = session
        .contexts
        .get(&ctx)
        .and_then(|c| c.download.clone())
        .unwrap_or(DownloadBehavior {
            name: "default".to_string(),
            path: String::new(),
            events: false,
        });
    let code = match behavior.name.as_str() {
        "deny" => 0,
        "allow" => 1,
        "allowAndName" => 2,
        _ => 3,
    };
    let route = held::download_route(code);
    let guid = new_guid();
    let suggested = download.suggested_name.clone();
    let total = download.expected_bytes.unwrap_or(0);
    let received = download.body.len() as u64;
    // the page-scoped (deprecated) events go out whatever the browser-level behavior asks for
    session.emit_event(
        "Page.downloadWillBegin",
        json!({"frameId": frame_id, "guid": guid, "url": download.url, "suggestedFilename": suggested}),
    );
    session.emit_event(
        "Page.downloadProgress",
        json!({"guid": guid, "totalBytes": total, "receivedBytes": 0, "state": "inProgress"}),
    );
    if behavior.events {
        session.emit_browser_event(
            "Browser.downloadWillBegin",
            json!({
                "frameId": frame_id,
                "guid": guid,
                "url": download.url,
                "suggestedFilename": suggested,
            }),
        );
        session.emit_browser_event(
            "Browser.downloadProgress",
            json!({
                "guid": guid,
                "totalBytes": total,
                "receivedBytes": 0,
                "state": "inProgress",
            }),
        );
    }
    // A download is written only when the behavior allows it and the body arrived whole: a
    // short body is canceled (`held::download_state`).
    let whole = held::download_state(received, total, true, false) == 1;
    let written = match route {
        Some(by_guid) if whole => {
            let file = if by_guid {
                guid.clone()
            } else {
                held::download_file_name(&suggested)
            };
            write_download(&behavior.path, &file, &download.body).is_ok()
        }
        _ => false,
    };
    let page_state =
        match held::download_state(if written { received } else { 0 }, total, true, !written) {
            1 => "completed",
            2 => "canceled",
            _ => "inProgress",
        };
    session.emit_event(
        "Page.downloadProgress",
        json!({"guid": guid, "totalBytes": total, "receivedBytes": if written { received } else { 0 }, "state": page_state}),
    );
    if behavior.events {
        let state =
            match held::download_state(if written { received } else { 0 }, total, true, !written) {
                1 => "completed",
                2 => "canceled",
                _ => "inProgress",
            };
        session.emit_browser_event(
            "Browser.downloadProgress",
            json!({
                "guid": guid,
                "totalBytes": total,
                "receivedBytes": if written { received } else { 0 },
                "state": state,
            }),
        );
    }
    Ok(json!({
        "frameId": frame_id,
        "loaderId": loader_id,
        "errorText": "net::ERR_ABORTED",
    }))
}

/// Write a download into `dir` under `name`, never over an existing file: a clash gets a
/// ` (n)` suffix before the extension.
fn write_download(dir: &str, name: &str, body: &[u8]) -> std::io::Result<()> {
    if dir.is_empty() {
        return Err(std::io::Error::other("no downloadPath"));
    }
    let base = std::path::Path::new(dir);
    std::fs::create_dir_all(base)?;
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), format!(".{ext}")),
        _ => (name.to_string(), String::new()),
    };
    let mut target = base.join(name);
    let mut n = 1;
    while target.exists() {
        target = base.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    std::fs::write(target, body)
}

/// A download guid in the form `Browser.downloadWillBegin` uses: 32 hex digits in five groups.
fn new_guid() -> String {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mixed = nanos ^ n.rotate_left(29);
    format!(
        "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
        (mixed >> 32) as u32,
        (mixed >> 16) as u16,
        (n as u16) & 0xfff,
        (nanos as u16) & 0xfff,
        mixed & 0xffff_ffff_ffff,
    )
}

/// `Browser.setDownloadBehavior`: `deny`, `allow`, `allowAndName`, or `default`, with the
/// `downloadPath` the files are written to. Refusals (-32602) are the kernel's order.
pub(super) fn set_download_behavior(session: &mut Session, params: &Value) -> R {
    let behavior = match params["behavior"].as_str() {
        Some("deny") => 0,
        Some("allow") => 1,
        Some("allowAndName") => 2,
        Some("default") => 3,
        Some(_) => 4,
        None => return Err((-32602, "behavior is required".to_string())),
    };
    let path = params["downloadPath"].as_str().unwrap_or("").to_string();
    let context = params["browserContextId"]
        .as_str()
        .unwrap_or("default")
        .to_string();
    let known = session.contexts.contains_key(&context);
    if let Err(msg) = held::check_download_params(behavior, !path.is_empty(), known) {
        return Err((-32602, msg.to_string()));
    }
    let name = params["behavior"].as_str().unwrap_or("default").to_string();
    let events = params["eventsEnabled"].as_bool().unwrap_or(false);
    if let Some(ctx) = session.contexts.get_mut(&context) {
        ctx.download = Some(DownloadBehavior { name, path, events });
    }
    Ok(empty())
}

/// `Runtime.runIfWaitingForDebugger`: releases a target created paused, which then loads the url
/// it was created with (`held::releases`). On a target that is not paused it does nothing.
pub(super) async fn run_if_waiting_for_debugger(session: &mut Session) -> R {
    let Some(id) = page_of(session) else {
        return Ok(empty());
    };
    let paused = session.page_state(id).held_start.is_some();
    if !held::releases(paused) {
        return Ok(empty());
    }
    let url = session.page_state(id).held_start.take().unwrap_or_default();
    if url.is_empty() || url == "about:blank" {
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
    } else {
        page_navigate(session, json!({ "url": url })).await?;
    }
    push_env(session, id).await;
    announce_info_change(session, id).await;
    Ok(empty())
}
