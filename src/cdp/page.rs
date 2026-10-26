use super::*;
use crate::engine::{DownloadAttr, PendingDownload};

// ─────────────────────────────────────────────────────────────────────────────
// PAGE DOMAIN: navigation, history, isolated worlds, screenshot
// ─────────────────────────────────────────────────────────────────────────────

/// The URL with its `#fragment` removed.
fn without_fragment(url: &str) -> &str {
    url.split_once('#').map_or(url, |(base, _)| base)
}

/// Resolve a navigation: `Ok(Some(response))` for a same-document (fragment) navigation that
/// was completed, `Ok(None)` when a real load is needed.
async fn try_same_document_navigation(
    session: &mut Session,
    id: u64,
    url: &str,
) -> Result<Option<Value>, (i64, String)> {
    if !url.contains('#') {
        return Ok(None);
    }
    {
        let engine = session.engine.lock().await;
        let current = engine.page_url(id).unwrap_or("");
        if current.is_empty()
            || current == "about:blank"
            || engine.page_document(id).is_none()
            || without_fragment(current) != without_fragment(url)
        {
            return Ok(None);
        }
    }
    {
        let mut engine = session.engine.lock().await;
        engine.push_history_entry(id, url);
    }
    if session.delivery(id).page {
        session.emit_event(
            "Page.navigatedWithinDocument",
            json!({"frameId": id.to_string(), "url": url}),
        );
    }
    Ok(Some(json!({ "frameId": id.to_string() })))
}

/// Fetch (or synthesise, for `about:blank`) the document for `url` on page `id`.
pub(in crate::cdp) async fn load_document(
    session: &mut Session,
    id: u64,
    url: &str,
    post: Option<&str>,
    download: Option<&DownloadAttr>,
) -> Result<(u16, Vec<(String, String)>), String> {
    let mut engine = session.engine.lock().await;
    // `about:blank` and the empty string are local-only: the transport client rejects them
    // with "URL: no host", and Chromium never issues a network request for them either.
    if url == "about:blank" || url.is_empty() {
        if engine.page_document(id).is_none() {
            let blank = "<!doctype html><html><head></head><body></body></html>";
            engine.set_page_html(id, blank, url)?;
        } else {
            engine.set_page_url(id, url)?;
        }
        engine.run_init_scripts(id)?;
        return Ok((200, Vec::new()));
    }
    engine.set_download_attr(id, download.cloned());
    let fetched = match post {
        Some(body) => engine.goto_post_async(id, url, body).await,
        None => engine.goto_async(id, url).await,
    };
    engine.set_download_attr(id, None);
    fetched?;
    let result = (
        engine.page_status(id).unwrap_or(0),
        engine.page_headers(id).unwrap_or_default(),
    );
    drop(engine);
    pw::glue::run_pending_scripts(session, id).await;
    Ok(result)
}

fn navigate_response(
    frame_id: &str,
    loader_id: &str,
    code: u16,
    headers: &[(String, String)],
) -> Value {
    json!({
        "frameId": frame_id,
        "loaderId": loader_id,
        "errorText": Value::Null,
        "responseCode": code,
        "responseHeaders": headers
            .iter()
            .map(|(name, value)| json!({"name": name, "value": value}))
            .collect::<Vec<_>>()
    })
}

/// Run a full document load of `url` on the current page and emit its events. A fetch failure
/// is a `Page.navigate` *result* with `errorText` (as in Chrome), not a protocol error.
pub(super) async fn run_navigation(
    session: &mut Session,
    url: &str,
    post: Option<&str>,
    download: Option<DownloadAttr>,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let frame_id = id.to_string();
    let _permit = session.acquire_navigation().await?;
    session.dismiss_open_dialog(id);
    let loader_id = session.begin_navigation(id);
    session.emit_nav_event(
        id,
        held::nav::FRAME_STARTED_LOADING,
        "Page.frameStartedLoading",
        json!({"frameId": frame_id}),
    );
    sync_init_scripts(session, id).await?;
    // An honoured `download` attribute on a `data:` link: the bytes are in the URL itself, so
    // the download is decoded here (the fetch path takes only network schemes).
    if download.as_ref().is_some_and(|d| d.honoured) {
        if let Some(pending) = data_url_download(url, download.as_ref()) {
            return domains::finish_download(session, id, &frame_id, &loader_id, pending).await;
        }
    }
    if url.starts_with("http://") || url.starts_with("https://") {
        let started = start_document_request(
            session,
            id,
            url,
            post.map(ToString::to_string),
            loader_id,
            _permit,
            download.clone(),
        )
        .await?;
        return Ok(match started {
            Started::Done(v) => v,
            Started::Deferred => {
                session.defer_response = true;
                Value::Null
            }
        });
    }
    match load_document(session, id, url, post, download.as_ref()).await {
        Ok((code, headers)) => {
            let download = session.engine.lock().await.take_download(id);
            if let Some(download) = download {
                return domains::finish_download(session, id, &frame_id, &loader_id, download)
                    .await;
            }
            session.emit_lifecycle(id, &frame_id, &loader_id, held::nav::INIT);
            emit_load_events(session, id, url, &loader_id, LoadKind::NewDocument);
            flush_page_events(session, id).await;
            Ok(navigate_response(&frame_id, &loader_id, code, &headers))
        }
        Err(e) => {
            domains::log_entry(
                session,
                id,
                2,
                "error",
                &format!("Failed to load resource: {}", net_error_text(&e)),
                url,
            );
            session.emit_nav_event(
                id,
                held::nav::FRAME_STOPPED_LOADING,
                "Page.frameStoppedLoading",
                json!({"frameId": frame_id}),
            );
            Ok(json!({
                "frameId": frame_id,
                "loaderId": loader_id,
                "errorText": net_error_text(&e),
            }))
        }
    }
}

/// The download of a `data:` URL: its decoded payload, its media type, and the `download`
/// attribute's name (`download` when the attribute has none). `None` when `url` is not `data:`.
fn data_url_download(url: &str, attr: Option<&DownloadAttr>) -> Option<PendingDownload> {
    let body = crate::render::images::decode_data_url(url)?;
    let meta = url.get(5..)?.split_once(',')?.0;
    let mime = meta.split(';').next().unwrap_or("").trim();
    let mime = if mime.is_empty() { "text/plain" } else { mime };
    let name = attr
        .map(|a| a.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "download".to_string());
    Some(PendingDownload {
        url: url.to_string(),
        suggested_name: name,
        status: 200,
        headers: vec![("Content-Type".to_string(), mime.to_string())],
        expected_bytes: Some(body.len() as u64),
        body,
    })
}

pub(super) async fn page_navigate(
    session: &mut Session,
    params: Value,
) -> Result<Value, (i64, String)> {
    let url = params["url"]
        .as_str()
        .ok_or((-32602, "missing url".to_string()))?;
    let id = target_id(session)?;
    if let Some(done) = try_same_document_navigation(session, id, url).await? {
        return Ok(done);
    }
    run_navigation(session, url, None, None).await
}

// Page.createIsolatedWorld — Playwright runs locators/title/content/click/fill in a
// SECOND "utility" world, and blocks until that world's execution context is announced.
// Without this, every utility-world op hangs forever (one missing handler, not N broken
// ops). Announce the isolated context and return its id; the ops then flow through the
// SAME callFunctionOn → evaluate path as main-world evaluate. ONE handler, no per-op code.
pub(super) fn emit_isolated_context(
    session: &Session,
    frame_id: &str,
    world_name: &str,
    ctx_id: u64,
) {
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

#[allow(clippy::unnecessary_wraps)]
pub(super) fn page_create_isolated_world(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let frame_id = params["frameId"]
        .as_str()
        .map(ToString::to_string)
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
    if let Ok(pid) = frame_id.parse::<u64>() {
        session.page_state(pid).contexts.push((
            ctx_id,
            format!("wf-ctx-{frame_id}-{ctx_id}"),
            world_name.clone(),
        ));
    }
    emit_isolated_context(session, &frame_id, &world_name, ctx_id);
    Ok(json!({ "executionContextId": ctx_id }))
}

pub(super) async fn page_reload(
    session: &mut Session,
    _params: Value,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let url = session_url(session, id).await;
    if url.is_empty() {
        return Err((-32000, "no document to reload".to_string()));
    }
    run_navigation(session, &url, None, None).await?;
    Ok(empty())
}

pub(super) async fn page_frame_tree(session: &mut Session) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let loader = session.loader_id(id);
    let engine = session.engine.lock().await;
    let url = engine.page_url(id).unwrap_or("").to_string();
    Ok(json!({
        "frameTree": {
            "frame": {
                "id": id.to_string(),
                "loaderId": loader,
                "url": url,
                "domainAndRegistry": "",
                "securityOrigin": origin_for_url(&url),
                "mimeType": "text/html",
                "secureContextType": "InsecureScheme",
                "crossOriginIsolatedContextType": "NotIsolated",
                "gatedAPIFeatures": []
            },
            "childFrames": []
        }
    }))
}

// Page.getNavigationHistory — the back/forward stack. Each entry is `{id, url, title,
// transitionType, ...}`; `currentIndex` is the index of the live entry. Playwright's
// `page.goBack()` and `page.goForward()` round-trip this through `navigateToHistoryEntry`
// below, so without BOTH handlers the harness's 10th action (`goBack`) silently does
// nothing and the composite score is reported against the wrong page.
pub(super) async fn page_get_navigation_history(
    session: &mut Session,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let (entries, current_index) = {
        let engine = session.engine.lock().await;
        engine
            .page_history(id)
            .ok_or((-32000, "no page".to_string()))?
    };
    let json_entries: Vec<Value> = entries
        .into_iter()
        .enumerate()
        .map(|(i, url)| {
            json!({
                "id": i as i64,
                "url": url,
                "title": "",
                "transitionType": "typed"
            })
        })
        .collect();
    Ok(json!({ "entries": json_entries, "currentIndex": current_index as i64 }))
}

// Page.navigateToHistoryEntry — Playwright's `page.goBack` / `page.goForward` path. Pulls
// the URL at `entryId`, navigates (which re-fetches, re-lifts, re-folds), emits the same
// frameNavigated + lifecycle event sequence as a fresh `Page.navigate`, and pushes a
// history entry. Forward entries past `entryId` are dropped (browsers truncate the
// forward stack on a back-then-navigate, matching Chrome's real behaviour).
pub(super) async fn page_navigate_to_history_entry(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let entry_id = params["entryId"]
        .as_i64()
        .ok_or((-32602, "missing entryId".to_string()))? as usize;
    let id = target_id(session)?;
    let frame_id = id.to_string();
    // A traversal between entries of one document (pushState, fragments) loads nothing.
    let same = session.engine.lock().await.traverse_same_document(id, entry_id);
    if let Some((old, new)) = same {
        {
            let mut engine = session.engine.lock().await;
            crate::cdp::same_document_traversal(&mut engine, id, entry_id, &old, &new);
        }
        if session.delivery(id).page {
            session.emit_event(
                "Page.navigatedWithinDocument",
                json!({"frameId": frame_id, "url": new}),
            );
        }
        flush_page_events(session, id).await;
        return Ok(json!({}));
    }
    let _permit = session.acquire_navigation().await?;
    session.dismiss_open_dialog(id);
    let loader_id = session.begin_navigation(id);
    session.emit_nav_event(
        id,
        held::nav::FRAME_STARTED_LOADING,
        "Page.frameStartedLoading",
        json!({"frameId": frame_id}),
    );
    session.emit_lifecycle(id, &frame_id, &loader_id, held::nav::INIT);
    sync_init_scripts(session, id).await?;
    let (url, response_code, response_headers) = {
        let mut engine = session.engine.lock().await;
        // Park the cursor on the requested entry (forward entries stay, as in a browser), so `goto_async`'s
        // `page_push_history` sees the entry as current and appends nothing.
        engine.set_history_cursor(id, entry_id);
        // If the fetch fails (DNS, TLS, offline), fall back to the local history-replay path
        // which only updates URL + cursor: Chromium commits the navigation synchronously.
        if engine.goto_history_entry(id, entry_id).await.is_err() {
            engine
                .goto_history_entry_local(id, entry_id)
                .map_err(|e| (-32000, e))?;
        }
        (
            engine.page_url(id).unwrap_or("").to_string(),
            engine.page_status(id).unwrap_or(0),
            engine.page_headers(id).unwrap_or_default(),
        )
    };
    emit_load_events(session, id, &url, &loader_id, LoadKind::NewDocument);
    flush_page_events(session, id).await;
    Ok(navigate_response(
        &frame_id,
        &loader_id,
        response_code,
        &response_headers,
    ))
}

/// Fixed default viewport for both `getLayoutMetrics` and `captureScreenshot` — webfold has
/// no per-page viewport-size setting yet (`Page.setDeviceMetricsOverride` is a no-op today),
/// so a caller that reads one and then captures the other gets consistent dimensions.
pub(super) const DEFAULT_VIEWPORT_W: i64 = 1920;
pub(super) const DEFAULT_VIEWPORT_H: i64 = 1080;
