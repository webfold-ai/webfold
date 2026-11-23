//! The CDP method dispatch table. This match is the capability authority: a method that has no
//! arm here and is not on the named no-op allowlist in `caps.rs` answers JSON-RPC -32601.

use super::*;
use crate::html_extract::algebra;

pub(in crate::cdp) async fn dispatch(
    session: &mut Session,
    method: &str,
    params: Value,
) -> Result<Value, (i64, String)> {
    let page = target_id(session).ok();
    if let Some(id) = page {
        pw::glue::net_begin(session, id).await;
    }
    if matches!(method, "Runtime.callFunctionOn" | "Runtime.evaluate") {
        session.current_call = Some((method.to_string(), params.clone()));
    }
    // a command that names a frame's context or object runs in the frame's page
    let routed = match method {
        "Runtime.evaluate"
        | "Runtime.callFunctionOn"
        | "Runtime.getProperties"
        | "Runtime.releaseObject"
        | "Runtime.awaitPromise"
        | "DOM.resolveNode" => match frames::page_for_params(session, &params).await {
            Some(p) if Some(p.to_string()) != session.target_id => {
                session.target_id.replace(p.to_string()).map(Some)
            }
            _ => None,
        },
        _ => None,
    };
    let page = if routed.is_some() {
        target_id(session).ok()
    } else {
        page
    };
    let mut out = dispatch_inner(session, method, params).await;
    if let Some(saved) = routed {
        session.target_id = saved;
    }
    for url in std::mem::take(&mut session.pending_opens) {
        let current = session.target_id.clone();
        let _ = target::target_create(session, json!({"url": url})).await;
        session.target_id = current;
    }
    if let Some(id) = page {
        pw::glue::net_end(session, id).await;
    }
    // A result with no exception carries no `exceptionDetails` at all, as in Chrome; a null there reads as a throw.
    if let Ok(v) = out.as_mut() {
        if let Some(o) = v.as_object_mut() {
            if o.get("exceptionDetails").is_some_and(Value::is_null) {
                o.remove("exceptionDetails");
            }
        }
    }
    out
}

async fn dispatch_inner(
    session: &mut Session,
    method: &str,
    params: Value,
) -> Result<Value, (i64, String)> {
    // Timers and microtasks that came due while the client was away run before its next call looks at the page.
    if !method.starts_with("Target.")
        && !method.starts_with("Browser.")
        && method != "Page.navigate"
    {
        if let Ok(id) = target_id(session) {
            pw::glue::run_deferred(session, id).await;
        }
    }
    match method {
        "webfold.getCapabilities" => Ok(caps::capability_report()),
        "webfold.getEmulation" => emulation_state(session),
        #[cfg(feature = "secrets")]
        "webfold.login" => login::webfold_login(session, &params).await,
        "webfold.getHandleStats" => pw::glue::handle_stats(session).await,
        "Runtime.releaseObject" => pw::glue::release_object(session, &params).await,
        "Runtime.releaseObjectGroup" => pw::glue::release_object_group(session, &params).await,
        "webfold.auditAccessibility" => webfold_audit_accessibility(session, &params).await,

        // Accessibility, CSS, DOMSnapshot (inspect.rs)
        "Accessibility.enable" => accessibility_enable(session, true),
        "Accessibility.disable" => accessibility_enable(session, false),
        "Accessibility.getFullAXTree" => ax_get_full_tree(session, &params).await,
        "Accessibility.getRootAXNode" => ax_get_root(session).await,
        "Accessibility.getPartialAXTree" => ax_get_partial_tree(session, &params).await,
        "Accessibility.queryAXTree" => ax_query_tree(session, &params).await,
        "CSS.enable" => css_enable(session, true),
        "CSS.disable" => css_enable(session, false),
        "CSS.getComputedStyleForNode" => css_get_computed_style(session, &params).await,
        "CSS.getMatchedStylesForNode" => css_get_matched_styles(session, &params).await,
        "CSS.forcePseudoState" => css_force_pseudo_state(session, &params).await,
        "CSS.getPlatformFontsForNode" => css_get_platform_fonts(session, &params).await,
        "DOMSnapshot.captureSnapshot" => dom_snapshot_capture(session, &params).await,
        "Emulation.canEmulate" => Ok(json!({"result": true})),
        "Emulation.setDeviceMetricsOverride" => set_device_metrics_override(session, &params).await,
        "Emulation.clearDeviceMetricsOverride" => clear_device_metrics_override(session).await,
        "Emulation.setVisibleSize" => set_visible_size(session, &params).await,
        "Emulation.setEmulatedMedia" => set_emulated_media(session, &params).await,
        "Emulation.setLocaleOverride" => set_locale_override(session, &params).await,
        "Emulation.setTimezoneOverride" => set_timezone_override(session, &params),
        "Emulation.setDefaultBackgroundColorOverride" => set_default_background(session, &params),
        "Emulation.setTouchEmulationEnabled" => set_touch_emulation(session, &params).await,
        "Emulation.setUserAgentOverride" => set_user_agent(session, &params).await,
        "Emulation.setScriptExecutionDisabled" => {
            set_script_execution_disabled(session, &params).await
        }
        "Emulation.setGeolocationOverride" => set_geolocation_override(session, &params).await,
        "Browser.getVersion" => Ok(browser_version()),

        // WebMCP (runtime.rs): the page's declarative and imperative tools
        "WebMCP.enable" => webmcp_enable(session, true).await,
        "WebMCP.disable" => webmcp_enable(session, false).await,
        "WebMCP.listTools" => webmcp_list_tools(session).await,
        "WebMCP.invokeTool" => webmcp_invoke_tool(session, &params).await,

        // Target
        "Target.setDiscoverTargets" => set_discover_targets(session, &params).await,
        "Target.createTarget" => target_create(session, params).await,
        "Target.closeTarget" => target_close(session, params).await,
        "Target.attachToTarget" => target_attach(session, &params).await,
        "Target.detachFromTarget" => target_detach(session, &params),
        "Target.activateTarget" => target_activate(session, &params).await,
        "Target.setAutoAttach" => set_auto_attach(session, &params).await,
        "Target.getTargets" => target_get_targets(session, &params).await,
        "Target.getTargetInfo" => target_get_info(session, &params).await,
        "Target.createBrowserContext" => create_browser_context(session, &params),
        "Target.getBrowserContexts" => get_browser_contexts(session),
        "Target.disposeBrowserContext" => dispose_browser_context(session, &params).await,
        "Browser.close" => browser_close(session).await,
        "Browser.getWindowForTarget" => get_window_for_target(session, &params),
        "Browser.getWindowBounds" => get_window_bounds(session, &params),
        "Browser.setWindowBounds" => set_window_bounds(session, &params).await,
        "Browser.grantPermissions" => grant_permissions(session, &params).await,
        "Browser.resetPermissions" => reset_permissions(session, &params).await,

        // Runtime.enable also announces the main-frame execution context, which
        // Playwright's page init waits on before any evaluate/locator/click.
        "Runtime.enable" => {
            domains::set_page_domain(session, "Runtime", true);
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

        // Held domains (`domains.rs`): their state is per page, and it gates their events.
        "Page.enable" => domains::page_domain(session, true),
        "Page.disable" => domains::page_domain(session, false),
        "Log.enable" => domains::log_domain(session, true),
        "Log.disable" => domains::log_domain(session, false),
        "Performance.enable" => domains::performance_domain(session, true),
        "Performance.disable" => domains::performance_domain(session, false),
        "Performance.getMetrics" => domains::performance_get_metrics(session).await,
        "ServiceWorker.enable" => extras::sw_enable(session).await,
        "ServiceWorker.deliverPushMessage" => extras::sw_deliver_push(session, &params).await,
        "ServiceWorker.dispatchSyncEvent" => {
            extras::sw_dispatch_sync(session, &params, false).await
        }
        "ServiceWorker.dispatchPeriodicSyncEvent" => {
            extras::sw_dispatch_sync(session, &params, true).await
        }
        "ServiceWorker.unregister" => extras::sw_unregister(session, &params).await,
        "ServiceWorker.stopWorker" => extras::sw_stop(session, &params, false).await,
        "ServiceWorker.stopAllWorkers" => extras::sw_stop(session, &params, true).await,
        "Network.setBypassServiceWorker" => {
            extras::network_set_bypass_service_worker(session, &params).await
        }
        "Page.setBypassCSP" => extras::page_set_bypass_csp(session, &params).await,
        "Audits.enable" => domains::audits_domain(session, true),
        "Audits.disable" => domains::audits_domain(session, false),
        "Emulation.setFocusEmulationEnabled" => {
            domains::set_focus_emulation(session, &params).await
        }
        "Browser.setDownloadBehavior" => domains::set_download_behavior(session, &params),
        "Network.setCacheDisabled" => domains::network_set_cache_disabled(session, &params).await,
        "Runtime.runIfWaitingForDebugger" => domains::run_if_waiting_for_debugger(session).await,

        // Domain enables: recorded in `enabled_domains`, no other effect.
        "DOM.enable"
        | "Console.enable"
        | "Security.enable"
        | "Overlay.enable"
        | "IO.enable"
        | "Input.enable"
        | "Profiler.enable"
        | "Tracing.enable"
        | "Storage.enable"
        | "IndexedDB.enable"
        | "CacheStorage.enable"
        | "Database.enable" => {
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
        "Page.bringToFront" => page_bring_to_front(session).await,
        "Page.handleJavaScriptDialog" => page_handle_dialog(session, &params).await,
        "Page.setInterceptFileChooserDialog" => page_set_intercept_file_chooser(session, &params),
        "Runtime.addBinding" => runtime_add_binding(session, &params).await,
        "Runtime.removeBinding" => runtime_remove_binding(session, &params).await,
        "Page.printToPDF" => page_print_to_pdf(session, &params).await,
        "Page.getLayoutMetrics" => page_get_layout_metrics(session).await,
        "Page.captureScreenshot" => page_capture_screenshot(session, &params).await,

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
        "DOM.getFrameOwner" => dom_get_frame_owner(session, &params).await,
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
        "Network.getRequestPostData" => network_get_request_post_data(session, &params),
        "Network.loadNetworkResource" => {
            extras::network_load_network_resource(session, &params).await
        }
        "IO.read" => extras::io_read(session, &params),
        "IO.close" => extras::io_close(session, &params),
        "IO.resolveBlob" => extras::io_resolve_blob(session, &params).await,
        "Autofill.trigger" | "Autofill.setAddresses" | "Autofill.enable" | "Autofill.disable" => {
            Ok(empty())
        }
        "Network.getCookies" => network_get_cookies(session, &params).await,
        "Network.getAllCookies" | "Storage.getCookies" => network_get_all_cookies(session, &params),
        "Network.setCookie"
        | "Network.setCookies"
        | "Storage.setCookies"
        | "Network.deleteCookies"
        | "Network.clearBrowserCookies"
        | "Storage.clearCookies" => {
            let r = match method {
                "Network.setCookie" => network_set_cookie(session, &params),
                "Network.setCookies" | "Storage.setCookies" => {
                    network_set_cookies(session, &params)
                }
                "Network.deleteCookies" => network_delete_cookies(session, &params),
                _ => network_clear_cookies(session, &params),
            };
            // `document.cookie` of every open page reads the jar as it is now
            let ids: Vec<u64> = session.pages.keys().copied().collect();
            for id in ids {
                pw::glue::cookies_to_page(session, id).await;
            }
            r
        }
        "Fetch.enable" => fetch_enable(session, &params),
        "Fetch.disable" => fetch_disable(session),
        "Fetch.continueRequest" => fetch_continue_request(session, &params).await,
        "Fetch.fulfillRequest" => fetch_fulfill_request(session, &params).await,
        "Fetch.continueResponse" => fetch_continue_response(session, &params).await,
        "Fetch.continueWithAuth" => fetch_continue_with_auth(session, &params).await,
        "Fetch.getResponseBody" => fetch_get_response_body(session, &params).await,
        "Fetch.takeResponseBodyAsStream" => {
            fetch_take_response_body_as_stream(session, &params).await
        }
        "Fetch.failRequest" => fetch_fail_request(session, &params).await,

        // `Input.dispatchMouseEvent` — translates Playwright's mouse-event stream into webfold's
        // native link-navigation path (left click on an `<a href>` only).
        "Input.dispatchMouseEvent" => input_dispatch_mouse_event(session, &params).await,
        "Input.dispatchKeyEvent" => input_dispatch_key_event(session, &params).await,
        "Input.insertText" => input_insert_text(session, &params).await,
        "Input.dispatchTouchEvent" => input_dispatch_touch_event(session, &params).await,

        // Methods completing the surface DevTools-style clients and the Lexbench/Kernel suites call (`extras.rs`).
        "DOM.setAttributeValue" => extras::dom_set_attribute_value(session, &params).await,
        "DOM.removeAttribute" => extras::dom_remove_attribute(session, &params).await,
        "DOM.setAttributesAsText" => extras::dom_set_attributes_as_text(session, &params).await,
        "DOM.setNodeValue" => extras::dom_set_node_value(session, &params).await,
        "DOM.removeNode" => extras::dom_remove_node(session, &params).await,
        "DOM.moveTo" => extras::dom_move_to(session, &params).await,
        "DOM.setNodeName" => extras::dom_set_node_name(session, &params).await,
        "DOM.setOuterHTML" => extras::dom_set_outer_html(session, &params).await,
        "DOM.requestNode" => extras::dom_request_node(session, &params).await,
        "Runtime.awaitPromise" => extras::runtime_await_promise(session, &params).await,
        "Runtime.compileScript" => extras::runtime_compile_script(session, &params).await,
        "Runtime.runScript" => extras::runtime_run_script(session, &params).await,
        "Runtime.globalLexicalScopeNames" => {
            extras::runtime_global_lexical_scope_names(session).await
        }
        "Runtime.queryObjects" => extras::runtime_query_objects(session, &params).await,
        "Runtime.disable" => {
            domains::set_page_domain(session, "Runtime", false);
            Ok(empty())
        }
        "Page.searchInResource" => extras::page_search_in_resource(session, &params).await,
        "Page.resetNavigationHistory" => extras::page_reset_navigation_history(session).await,
        "Page.close" => extras::page_close(session).await,
        "Page.getAppManifest" => extras::page_get_app_manifest(session).await,
        "Browser.getBrowserCommandLine" => extras::browser_get_command_line(),
        "Browser.setPermission" => extras::browser_set_permission(session, &params).await,
        "Schema.getDomains" => extras::schema_get_domains(),
        "Target.attachToBrowserTarget" => extras::target_attach_to_browser_target(session),
        "Input.synthesizeScrollGesture" => {
            extras::input_synthesize_scroll_gesture(session, &params).await
        }
        "DOMStorage.getDOMStorageItems" => extras::dom_storage_get_items(session, &params).await,
        "DOMStorage.setDOMStorageItem" => extras::dom_storage_set_item(session, &params).await,
        "DOMStorage.removeDOMStorageItem" => {
            extras::dom_storage_remove_item(session, &params).await
        }
        "DOMStorage.clear" => extras::dom_storage_clear(session, &params).await,
        "Profiler.startPreciseCoverage" => extras::profiler_start_precise_coverage(),
        "Profiler.takePreciseCoverage" => extras::profiler_take_precise_coverage(),
        "Profiler.getBestEffortCoverage" => extras::profiler_best_effort_coverage(),
        "Profiler.start" => extras::profiler_start(session).await,
        "Profiler.stop" => extras::profiler_stop(session).await,
        "Tracing.start" => extras::tracing_start(session, &params),
        "Tracing.end" => extras::tracing_end(session),
        "Debugger.enable" => debugger::enable(session).await,
        "Debugger.disable" => debugger::disable(session).await,
        "Debugger.pause" => debugger::pause(session).await,
        "Debugger.resume"
        | "Debugger.stepOver"
        | "Debugger.stepInto"
        | "Debugger.stepOut"
        | "Debugger.continueToLocation" => debugger::not_paused(),
        "Debugger.getScriptSource" => debugger::get_script_source(session, &params),
        "Debugger.searchInContent" => debugger::search_in_content(session, &params),
        "Debugger.getPossibleBreakpoints" => debugger::get_possible_breakpoints(session, &params),
        "Debugger.setBreakpoint" => debugger::set_breakpoint(session, &params).await,
        "Debugger.removeBreakpoint" => debugger::remove_breakpoint(session, &params).await,
        "Debugger.setBreakpointsActive" => debugger::set_breakpoints_active(session, &params).await,
        "Debugger.setSkipAllPauses" => debugger::set_skip_all_pauses(session, &params).await,
        "Debugger.setPauseOnExceptions" => debugger::set_pause_on_exceptions(session, &params),
        "Debugger.setBreakpointByUrl" => debugger::set_breakpoint_by_url(session, &params).await,
        "Debugger.setInstrumentationBreakpoint" => {
            extras::debugger_set_instrumentation_breakpoint(&params)
        }
        "DOMDebugger.getEventListeners" => {
            extras::dom_debugger_get_event_listeners(session, &params).await
        }

        // Named, acknowledged no-ops (see `caps::NOOP`): the request is accepted and nothing
        // happens. Anything not listed anywhere answers -32601 instead of silently succeeding.
        m if caps::is_noop(m) => Ok(empty()),
        m => Err(unsupported(m)),
    }
}

pub(super) fn browser_version() -> Value {
    json!({
        "protocolVersion": "1.3",
        "product": "Chrome/150.0.7871.49",
        "revision": "@7ab03afd1c9903523ed81ffbb459a307bcb8a0bf",
        "userAgent": "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Safari/537.36",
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

/// `Page.printToPDF`: a PDF of the whole document, vector text and rules with embedded fonts,
/// raster only for images and other ops the painter draws (see `crate::pdf_out`). Honors
/// `paperWidth`, `paperHeight` (inches, default US Letter), `landscape`, the four margins
/// (inches, default 1 cm), `scale` (0.1-2) and `pageRanges`: the document is laid out at the
/// printable width (96 px per inch, divided by `scale`) and cut into paper-height pages, and
/// the pages a range names are printed in document order, once each.
/// Options this renderer cannot produce are refused with -32602 rather than ignored:
/// `displayHeaderFooter`, `preferCSSPageSize`, `transferMode: "ReturnAsStream"`,
/// `generateTaggedPDF` and `generateDocumentOutline`. `printBackground` is accepted, but the
/// background is always included. A parameter of the wrong type is -32602 too.
async fn page_print_to_pdf(session: &mut Session, params: &Value) -> Result<Value, (i64, String)> {
    let print = PrintOptions::from_params(params)?;
    let id = target_id(session)?;
    let (vw, vh) = print.layout_viewport();
    let media = session.page_state(id).emu.media_features(vw, vh);
    let layout = session
        .engine
        .lock()
        .await
        .with_document(id, |doc| {
            let doc = emulation::with_media_applied(doc, &media);
            crate::render::page::layout_for_print(
                &doc,
                &crate::render::NoImages,
                vw.clamp(1, i64::from(u32::MAX)) as u32,
                vh.clamp(1, i64::from(u32::MAX)) as u32,
            )
        })
        .ok_or((-32000, "no document".to_string()))?
        .map_err(|e| (-32000, format!("Cannot print to PDF: {e}")))?;
    let mut geometry = crate::pdf_out::PdfGeometry {
        paper: print.paper(),
        margins: print.margins(),
        scale: print.scale(),
        pages: None,
    };
    // The selection is judged against the laid-out page count, after layout.
    let total = crate::pdf_out::page_count(layout.content_height, &geometry)
        .map_err(|e| (-32000, format!("Cannot print to PDF: {e}")))?;
    let selected = crate::pdf_out::select_pages(&print.page_ranges, total);
    let ranges_ok = print
        .page_ranges
        .iter()
        .all(|&(first, last)| algebra::pdf_range_ok(first, last));
    match algebra::pdf_select_outcome(ranges_ok, selected.len() as u32) {
        1 => return Err((-32602, "Page range syntax error".to_string())),
        2 => return Err((-32602, "Page range exceeds page count".to_string())),
        _ => {}
    }
    geometry.pages = Some(selected);
    let pdf = crate::pdf_out::build_pdf(&layout, &crate::render::NoImages, &geometry)
        .map_err(|e| (-32000, e.to_string()))?;
    Ok(json!({ "data": crate::render::base64_encode(&pdf) }))
}

/// `Page.printToPDF` parameters, validated by the proven kernels (`MoliSpec.PrintPdf`). The
/// sheet is held in integers: lengths in micro-inches as printed, the scale in millionths.
#[derive(Debug, Clone, PartialEq)]
struct PrintOptions {
    /// The sheet as printed, landscape applied, in micro-inches.
    width_uin: u64,
    height_uin: u64,
    /// Top, right, bottom, left, in micro-inches, each on its named edge.
    margin_uin: [u64; 4],
    /// The content box, in micro-inches.
    content_w_uin: u64,
    content_h_uin: u64,
    /// The scale in millionths.
    scale_millionths: u64,
    /// `(first, last)` 1-based inclusive page ranges in request order; empty prints every page.
    page_ranges: Vec<(u32, u32)>,
}

/// A length or scale in millionths of its unit, `round(v * 1e6)`, after refusing a negative or
/// non-finite value. A value too large for 64 bits saturates and the kernels refuse it.
fn millionths(key: &str, value: f64) -> Result<u64, (i64, String)> {
    if !value.is_finite() || value < 0.0 {
        return Err((-32602, format!("{key} must be a non-negative number")));
    }
    Ok((value * 1e6).round() as u64)
}

/// A micro-inch length as micro-points in PDF points. Only called on lengths the kernels have
/// accepted, so the conversion fits in 64 bits.
fn points(micro_in: u64) -> f64 {
    algebra::pdf_points(micro_in).1 as f64 / 1e6
}

impl PrintOptions {
    fn from_params(params: &Value) -> Result<Self, (i64, String)> {
        let invalid = |message: String| (-32602, message);
        let number = |key: &str, default: f64| -> Result<f64, (i64, String)> {
            match params.get(key) {
                None | Some(Value::Null) => Ok(default),
                Some(value) => value
                    .as_f64()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| (-32602, format!("{key} must be a number"))),
            }
        };
        let flag = |key: &str| -> Result<bool, (i64, String)> {
            match params.get(key) {
                None | Some(Value::Null) => Ok(false),
                Some(Value::Bool(value)) => Ok(*value),
                Some(_) => Err((-32602, format!("{key} must be a boolean"))),
            }
        };
        for unsupported in [
            "displayHeaderFooter",
            "preferCSSPageSize",
            "generateTaggedPDF",
            "generateDocumentOutline",
        ] {
            if flag(unsupported)? {
                return Err(invalid(format!(
                    "{unsupported} is not supported by the raster PDF renderer"
                )));
            }
        }
        flag("printBackground")?;
        match params
            .get("transferMode")
            .filter(|v| !v.is_null())
            .map(Value::as_str)
        {
            None | Some(Some("ReturnAsBase64")) => {}
            Some(Some("ReturnAsStream")) => {
                return Err(invalid(
                    "transferMode ReturnAsStream is not supported; use ReturnAsBase64".to_string(),
                ));
            }
            Some(_) => {
                return Err(invalid(
                    "transferMode must be ReturnAsBase64 or ReturnAsStream".to_string(),
                ));
            }
        }
        const CM_IN: f64 = 1.0 / 2.54;
        let landscape = flag("landscape")?;
        let paper_w = millionths("paperWidth", number("paperWidth", 8.5)?)?;
        let paper_h = millionths("paperHeight", number("paperHeight", 11.0)?)?;
        let (width_uin, height_uin) = algebra::pdf_orient(landscape, paper_w, paper_h);
        let margin =
            |key: &str| -> Result<u64, (i64, String)> { millionths(key, number(key, CM_IN)?) };
        let margin_uin = [
            margin("marginTop")?,
            margin("marginRight")?,
            margin("marginBottom")?,
            margin("marginLeft")?,
        ];
        let [top, right, bottom, left] = margin_uin;
        let scale_millionths = millionths("scale", number("scale", 1.0)?)?;
        if !algebra::pdf_scale_ok(scale_millionths) {
            return Err(invalid("scale is outside [0.1 - 2]".to_string()));
        }
        let (content_ok_w, content_w_uin) = algebra::pdf_content_extent(width_uin, left, right);
        if !content_ok_w {
            return Err(invalid("content area is empty".to_string()));
        }
        let (content_ok_h, content_h_uin) = algebra::pdf_content_extent(height_uin, top, bottom);
        if !content_ok_h {
            return Err(invalid("content area is empty".to_string()));
        }
        let too_large = "paper size is too large for a PDF page".to_string();
        for length in [width_uin, height_uin, content_w_uin, content_h_uin]
            .into_iter()
            .chain(margin_uin)
        {
            if !algebra::pdf_points(length).0 {
                return Err(invalid(too_large));
            }
        }
        let page_ranges = match params.get("pageRanges") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::String(ranges)) => parse_page_ranges(ranges).map_err(invalid)?,
            Some(_) => return Err(invalid("pageRanges must be a string".to_string())),
        };
        if page_ranges
            .iter()
            .any(|&(first, last)| !algebra::pdf_range_ok(first, last))
        {
            return Err(invalid("Page range syntax error".to_string()));
        }
        Ok(Self {
            width_uin,
            height_uin,
            margin_uin,
            content_w_uin,
            content_h_uin,
            scale_millionths,
            page_ranges,
        })
    }

    /// The scale as the PDF writer takes it.
    fn scale(&self) -> f64 {
        self.scale_millionths as f64 / 1e6
    }

    /// CSS layout viewport for the printable box: the content box at 96 px per inch, divided
    /// by the scale.
    fn layout_viewport(&self) -> (i64, i64) {
        let css = |micro_in: u64| micro_in as f64 / 1e6 * 96.0 / self.scale();
        (
            css(self.content_w_uin).round().max(1.0) as i64,
            css(self.content_h_uin).round().max(1.0) as i64,
        )
    }

    fn paper(&self) -> crate::pdf_out::PageSize {
        crate::pdf_out::PageSize {
            width_pt: points(self.width_uin),
            height_pt: points(self.height_uin),
        }
    }

    fn margins(&self) -> crate::pdf_out::Margins {
        let [top, right, bottom, left] = self.margin_uin;
        crate::pdf_out::Margins {
            top_pt: points(top),
            right_pt: points(right),
            bottom_pt: points(bottom),
            left_pt: points(left),
        }
    }
}

/// `pageRanges` (`"1-5, 8, 11-13"`, `"3-"`, `"-4"`, `"-"`) as 1-based inclusive `(first, last)`
/// pairs in request order, with Chromium's grammar (`TextPageRangesToPageRanges`): an empty item
/// is skipped, an open start is page 1, an open end is `u32::MAX`, and a number that does not fit
/// in `u32` is a syntax error. Whether a range is well formed is decided by `pdf_range_ok`.
fn parse_page_ranges(ranges: &str) -> Result<Vec<(u32, u32)>, String> {
    let syntax = || format!("Page range syntax error: {ranges:?}");
    let number = |s: &str| -> Option<u32> {
        if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
            s.parse().ok()
        } else {
            None
        }
    };
    let mut pairs = Vec::new();
    for item in ranges.split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let pair = match item.split_once('-') {
            None => {
                let page = number(item).ok_or_else(syntax)?;
                (page, page)
            }
            Some((start, end)) => {
                let (start, end) = (start.trim(), end.trim());
                let first = if start.is_empty() {
                    1
                } else {
                    number(start).ok_or_else(syntax)?
                };
                let last = if end.is_empty() {
                    u32::MAX
                } else {
                    number(end).ok_or_else(syntax)?
                };
                (first, last)
            }
        };
        pairs.push(pair);
    }
    Ok(pairs)
}

#[cfg(test)]
mod print_to_pdf_tests {
    use super::*;

    /// The CDP error message of a request that must be refused with -32602.
    fn refused(params: Value) -> String {
        let (code, message) = PrintOptions::from_params(&params).unwrap_err();
        assert_eq!(code, -32602, "{params}");
        message
    }

    #[test]
    fn defaults_are_letter_with_one_centimetre_margins() {
        let print = PrintOptions::from_params(&json!({})).unwrap();
        assert_eq!((print.width_uin, print.height_uin), (8_500_000, 11_000_000));
        assert_eq!(print.margin_uin, [393_701; 4]);
        assert_eq!(print.scale_millionths, 1_000_000);
        assert!(print.page_ranges.is_empty());
        assert_eq!(print.paper().width_pt, 612.0);
        assert_eq!(print.paper().height_pt, 792.0);
        assert_eq!(print.layout_viewport(), (740, 980));
    }

    #[test]
    fn playwright_defaults_are_accepted_and_landscape_a4_is_honoured() {
        let playwright = json!({
            "landscape": false, "displayHeaderFooter": false, "printBackground": false,
            "scale": 1, "paperWidth": 8.5, "paperHeight": 11,
            "marginTop": 0, "marginBottom": 0, "marginLeft": 0, "marginRight": 0,
            "pageRanges": "", "preferCSSPageSize": false
        });
        let print = PrintOptions::from_params(&playwright).unwrap();
        assert_eq!(print.layout_viewport(), (816, 1056));
        let a4 = json!({ "paperWidth": 8.27, "paperHeight": 11.69, "landscape": true,
            "marginTop": 0, "marginBottom": 0, "marginLeft": 0, "marginRight": 0, "scale": 2 });
        let print = PrintOptions::from_params(&a4).unwrap();
        assert_eq!(print.paper().width_pt, 841.68);
        assert_eq!(print.paper().height_pt, 595.44);
        assert_eq!(print.layout_viewport(), (561, 397));
    }

    #[test]
    fn scale_is_bounded_by_the_proven_range() {
        assert!(PrintOptions::from_params(&json!({ "scale": 0.1 })).is_ok());
        assert!(PrintOptions::from_params(&json!({ "scale": 2 })).is_ok());
        refused(json!({ "scale": 0.09 }));
        refused(json!({ "scale": 2.01 }));
        refused(json!({ "scale": -1 }));
    }

    #[test]
    fn unsupported_options_and_bad_ranges_are_refused() {
        for params in [
            json!({ "displayHeaderFooter": true }),
            json!({ "preferCSSPageSize": true }),
            json!({ "transferMode": "ReturnAsStream" }),
            json!({ "transferMode": "ReturnAsFile" }),
            json!({ "pageRanges": "3-1" }),
            json!({ "pageRanges": "0" }),
            json!({ "pageRanges": "4294967296" }),
            json!({ "pageRanges": "1-2-3" }),
            json!({ "marginLeft": 5, "marginRight": 5 }),
        ] {
            refused(params);
        }
    }

    #[test]
    fn wrong_typed_parameters_are_refused_not_ignored() {
        refused(json!({ "pageRanges": 3 }));
        refused(json!({ "landscape": "true" }));
        refused(json!({ "displayHeaderFooter": "yes" }));
        refused(json!({ "printBackground": 1 }));
    }

    #[test]
    fn lengths_beyond_a_64_bit_point_value_are_refused() {
        let message = refused(json!({ "paperWidth": 1e300 }));
        assert!(message.contains("too large"), "{message}");
        refused(json!({ "paperHeight": 1e300, "landscape": true }));
        refused(json!({ "paperWidth": -1 }));
    }

    #[test]
    fn page_ranges_follow_chromium_grammar() {
        assert_eq!(parse_page_ranges("1-3, 5").unwrap(), vec![(1, 3), (5, 5)]);
        assert_eq!(
            parse_page_ranges("3,1,1").unwrap(),
            vec![(3, 3), (1, 1), (1, 1)]
        );
        assert_eq!(parse_page_ranges("1,,3,").unwrap(), vec![(1, 1), (3, 3)]);
        assert_eq!(parse_page_ranges("2-").unwrap(), vec![(2, u32::MAX)]);
        assert_eq!(parse_page_ranges("-4").unwrap(), vec![(1, 4)]);
        assert_eq!(parse_page_ranges("-").unwrap(), vec![(1, u32::MAX)]);
        assert_eq!(parse_page_ranges("1-20000").unwrap(), vec![(1, 20_000)]);
        assert_eq!(
            parse_page_ranges("4294967295").unwrap(),
            vec![(u32::MAX, u32::MAX)]
        );
        assert!(parse_page_ranges("").unwrap().is_empty());
        for bad in ["a", "+1", "1.5", "1-2-3", "4294967296", "1 2"] {
            assert!(parse_page_ranges(bad).is_err(), "{bad}");
        }
        // A zero or reversed range parses; the kernel refuses it.
        assert_eq!(parse_page_ranges("0").unwrap(), vec![(0, 0)]);
        assert!(!algebra::pdf_range_ok(0, 0));
        assert!(!algebra::pdf_range_ok(3, 1));
    }
}
