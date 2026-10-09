//! The CDP method dispatch table. This match is the capability authority: a method that has no
//! arm here and is not on the named no-op allowlist in `caps.rs` answers JSON-RPC -32601.

use super::*;

pub(super) async fn dispatch(
    session: &mut Session,
    method: &str,
    params: Value,
) -> Result<Value, (i64, String)> {
    match method {
        "webfold.getCapabilities" => Ok(caps::capability_report()),
        "Browser.getVersion" => Ok(browser_version()),

        // Target
        "Target.setDiscoverTargets" => {
            let discover = params["discover"].as_bool().unwrap_or(true);
            if discover {
                session.enabled_domains.mark("Target".into());
            }
            Ok(empty())
        }
        "Target.createTarget" => target_create(session, params).await,
        "Target.closeTarget" => target_close(session, params).await,
        "Target.attachToTarget" => target_attach(session, &params),
        "Target.setAutoAttach" => {
            session.auto_attach = params["autoAttach"].as_bool().unwrap_or(true);
            session.enabled_domains.mark("Target".into());
            if let Some(tid) = session.target_id.clone() {
                emit_attached(session, &tid);
            }
            Ok(empty())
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
                .map(ToString::to_string)
                .or_else(|| session.target_id.clone())
                .unwrap_or_else(|| "1".to_string());
            Ok(json!({ "targetInfo": target_info_for(&tid, "about:blank") }))
        }
        "Target.createBrowserContext" => Ok(json!({ "browserContextId": "default" })),
        "Target.getBrowserContexts" => Ok(json!({ "browserContextIds": [] })),

        // Runtime.enable also announces the main-frame execution context, which
        // Playwright's page init waits on before any evaluate/locator/click.
        "Runtime.enable" => {
            session.enabled_domains.mark("Runtime".into());
            if let Some(tid) = session.target_id.clone() {
                let url = match target_id(session) {
                    Ok(id) => session_url(session, id).await,
                    Err(_) => String::new(),
                };
                let origin = if url.is_empty() || url == "about:blank" {
                    String::new()
                } else {
                    origin_for_url(&url)
                };
                if let Ok(id) = target_id(session) {
                    session.announce_contexts(id, &tid, &origin);
                } else {
                    let ctx_id = session.next_node_id();
                    emit_execution_context(session, &tid, ctx_id, &origin);
                }
            }
            Ok(empty())
        }

        // Domain enables: recorded in `enabled_domains`, no other effect.
        "Page.enable"
        | "DOM.enable"
        | "Console.enable"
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
            Ok(empty())
        }

        "Page.navigate" => page_navigate(session, params).await,
        "Page.createIsolatedWorld" => page_create_isolated_world(session, &params),
        "Page.reload" => page_reload(session, params).await,
        "Page.getFrameTree" | "Page.getResourceTree" => page_frame_tree(session).await,
        "Page.getNavigationHistory" => page_get_navigation_history(session).await,
        "Page.navigateToHistoryEntry" => page_navigate_to_history_entry(session, &params).await,
        "Page.setLifecycleEventsEnabled" => page_set_lifecycle_events_enabled(session, &params),
        "Page.addScriptToEvaluateOnNewDocument" => page_add_script(session, &params).await,
        "Page.removeScriptToEvaluateOnNewDocument" => page_remove_script(session, &params).await,
        "Page.setDocumentContent" => page_set_document_content(session, &params).await,
        "Page.bringToFront" => page_bring_to_front(session),
        "Page.handleJavaScriptDialog" => page_handle_dialog(session, &params),
        "Page.setInterceptFileChooserDialog" => page_set_intercept_file_chooser(session, &params),
        "Runtime.addBinding" => runtime_add_binding(session, &params).await,
        "Runtime.removeBinding" => runtime_remove_binding(session, &params).await,
        "Page.printToPDF" => Err(unsupported("Page.printToPDF")),
        "Page.getLayoutMetrics" => Ok(json!({
            "layoutViewport": {"x":0,"y":0,"width":DEFAULT_VIEWPORT_W,"height":DEFAULT_VIEWPORT_H},
            "contentSize": {"x":0,"y":0,"width":DEFAULT_VIEWPORT_W,"height":DEFAULT_VIEWPORT_H}
        })),
        "Page.captureScreenshot" => page_capture_screenshot(session, &params),

        // Runtime
        "Runtime.evaluate" => runtime_evaluate(session, params).await,
        "Runtime.callFunctionOn" => runtime_call_function_on(session, params).await,
        // Reads the live DOM (and any number-as-`node:i` handle returned by a prior
        // `getBoxModel`/`resolveNode`) so Playwright's `(node) => node.textContent` style
        // property walk works.
        "Runtime.getProperties" => runtime_get_properties(session, &params).await,

        // DOM
        "DOM.getDocument" => dom_get_document(session, &params).await,
        "DOM.requestChildNodes" => dom_request_child_nodes(session, &params).await,
        "DOM.querySelector" => dom_query_selector(session, &params).await,
        "DOM.querySelectorAll" => dom_query_selector_all(session, &params).await,
        "DOM.getOuterHTML" => dom_get_outer_html(session, &params).await,
        "DOM.describeNode" => dom_describe_node(session, &params).await,
        "DOM.resolveNode" => dom_resolve_node(session, &params).await,
        "DOM.getAttributes" => dom_get_attributes(session, &params).await,
        "DOM.focus" => dom_focus(session, &params).await,
        "DOM.setFileInputFiles" => dom_set_file_input_files(session, &params).await,
        "DOM.getFrameOwner" => dom_get_frame_owner(session, &params),
        "DOM.getNodeForLocation" => dom_get_node_for_location(session, &params).await,
        "DOM.performSearch" => dom_perform_search(session, &params).await,
        "DOM.getSearchResults" => dom_get_search_results(session, &params),
        "DOM.discardSearchResults" => dom_discard_search_results(session, &params),
        "DOM.getFlattenedDocument" => dom_get_flattened_document(session, &params).await,
        "DOM.getBoxModel" => dom_get_box_model(session, &params).await,
        "DOM.getContentQuads" => dom_get_content_quads(session, &params).await,
        "DOM.scrollIntoViewIfNeeded" => dom_scroll_into_view_if_needed(session, &params).await,

        // Network, Fetch, Storage
        "Network.enable" => network_enable(session),
        "Network.disable" => network_disable(session),
        "Network.setExtraHTTPHeaders" => network_set_extra_http_headers(session, &params),
        "Network.setUserAgentOverride" => set_user_agent(session, &params).await,
        "Network.setBlockedURLs" => network_set_blocked_urls(session, &params),
        "Network.emulateNetworkConditions" => network_emulate_conditions(session, &params),
        "Network.getResponseBody" => network_get_response_body(session, &params),
        "Network.getCookies" => network_get_cookies(session, &params).await,
        "Network.getAllCookies" | "Storage.getCookies" => network_get_all_cookies(session, &params),
        "Network.setCookie" => network_set_cookie(session, &params),
        "Network.setCookies" | "Storage.setCookies" => network_set_cookies(session, &params),
        "Network.deleteCookies" => network_delete_cookies(session, &params),
        "Network.clearBrowserCookies" | "Storage.clearCookies" => {
            network_clear_cookies(session, &params)
        }
        "Fetch.enable" => fetch_enable(session, &params),
        "Fetch.disable" => fetch_disable(session),
        "Fetch.continueRequest" => fetch_continue_request(session, &params).await,
        "Fetch.fulfillRequest" => fetch_fulfill_request(session, &params).await,
        "Fetch.failRequest" => fetch_fail_request(session, &params).await,

        // `Input.dispatchMouseEvent` — translates Playwright's mouse-event stream into webfold's
        // native link-navigation path (left click on an `<a href>` only).
        "Input.dispatchMouseEvent" => input_dispatch_mouse_event(session, &params).await,
        "Input.dispatchKeyEvent" => input_dispatch_key_event(session, &params).await,
        "Input.insertText" => input_insert_text(session, &params).await,
        "Input.dispatchTouchEvent" => input_dispatch_touch_event(session, &params).await,

        // Named, acknowledged no-ops (see `caps::NOOP`): the request is accepted and nothing
        // happens. Anything not listed anywhere answers -32601 instead of silently succeeding.
        m if caps::is_noop(m) => Ok(empty()),
        m => Err(unsupported(m)),
    }
}

pub(super) fn target_info_for(target_id: &str, url: &str) -> Value {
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

pub(super) fn emit_attached(session: &mut Session, target_id: &str) {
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

pub(super) fn browser_version() -> Value {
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
pub(super) fn emit_execution_context(session: &Session, frame_id: &str, ctx_id: u64, origin: &str) {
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
