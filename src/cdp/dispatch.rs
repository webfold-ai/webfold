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
        "webfold.getEmulation" => emulation_state(session),
        "webfold.getHandleStats" => pw::glue::handle_stats(session),
        "Runtime.releaseObject" => pw::glue::release_object(session, &params),
        "Runtime.releaseObjectGroup" => pw::glue::release_object_group(session, &params),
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
        "Target.getTargets" => target_get_targets(session).await,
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
        "Page.bringToFront" => page_bring_to_front(session),
        "Page.handleJavaScriptDialog" => page_handle_dialog(session, &params),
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

/// `Page.printToPDF`: a raster-backed PDF of the whole document. Honors `paperWidth`,
/// `paperHeight` (inches, default US Letter), `landscape`, the four margins (inches, default
/// 1 cm), `scale` (0.1-2) and `pageRanges`: the document is laid out at the printable width
/// (96 px per inch, divided by `scale`), rasterized and sliced into paper-height pages.
/// Options this renderer cannot produce are refused with -32602 rather than ignored:
/// `displayHeaderFooter`, `preferCSSPageSize`, `transferMode: "ReturnAsStream"`,
/// `generateTaggedPDF` and `generateDocumentOutline`. `printBackground` is accepted, but the
/// raster always includes backgrounds. See `crate::pdf_out`.
async fn page_print_to_pdf(session: &mut Session, params: &Value) -> Result<Value, (i64, String)> {
    let print = PrintOptions::from_params(params)?;
    let id = target_id(session)?;
    let (vw, vh) = print.layout_viewport();
    let media = session.page_state(id).emu.media_features(vw, vh);
    let opts = crate::render::RenderOptions {
        viewport_w: vw.clamp(1, i64::from(u32::MAX)) as u32,
        viewport_h: vh.clamp(1, i64::from(u32::MAX)) as u32,
        full_page: true,
        format: crate::render::ScreenshotFormat::Png,
        ..Default::default()
    };
    let shot = session
        .engine
        .lock()
        .await
        .with_document(id, |doc| {
            let doc = emulation::with_media_applied(doc, &media);
            crate::render::render_page(&doc, None, &opts)
        })
        .ok_or((-32000, "no document".to_string()))?
        .map_err(|e| (-32000, format!("Cannot print to PDF: {e}")))?;
    // render_page only hands back encoded bytes; decode the PNG to get the RGBA raster back.
    let raster = transcode::png::decode(&shot.bytes)
        .map_err(|e| (-32000, format!("Cannot print to PDF: {e}")))?;
    let pdf = crate::pdf_out::build_raster_pdf_with(
        &raster.pixels,
        raster.width,
        raster.height,
        print.paper(),
        print.margins(),
        print.page_ranges.as_deref(),
    )
    .map_err(|e| {
        if e.0.contains("past the last page") {
            (-32602, format!("Page range exceeds page count: {e}"))
        } else {
            (-32000, e.to_string())
        }
    })?;
    Ok(json!({ "data": crate::render::base64_encode(&pdf) }))
}

/// `Page.printToPDF` parameters, in inches as CDP sends them.
#[derive(Debug, Clone, PartialEq)]
struct PrintOptions {
    paper_w_in: f64,
    paper_h_in: f64,
    /// Top, right, bottom, left.
    margin_in: [f64; 4],
    scale: f64,
    /// 0-based page indices, in request order; `None` prints every page.
    page_ranges: Option<Vec<usize>>,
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
        let flag = |key: &str| params.get(key).and_then(Value::as_bool).unwrap_or(false);
        for unsupported in [
            "displayHeaderFooter",
            "preferCSSPageSize",
            "generateTaggedPDF",
            "generateDocumentOutline",
        ] {
            if flag(unsupported) {
                return Err(invalid(format!(
                    "{unsupported} is not supported by the raster PDF renderer"
                )));
            }
        }
        if params.get("transferMode").and_then(Value::as_str) == Some("ReturnAsStream") {
            return Err(invalid(
                "transferMode ReturnAsStream is not supported; use ReturnAsBase64".to_string(),
            ));
        }
        const CM_IN: f64 = 1.0 / 2.54;
        let (mut paper_w_in, mut paper_h_in) =
            (number("paperWidth", 8.5)?, number("paperHeight", 11.0)?);
        if flag("landscape") {
            std::mem::swap(&mut paper_w_in, &mut paper_h_in);
        }
        let margin_in = [
            number("marginTop", CM_IN)?,
            number("marginRight", CM_IN)?,
            number("marginBottom", CM_IN)?,
            number("marginLeft", CM_IN)?,
        ];
        let scale = number("scale", 1.0)?;
        if !(0.1..=2.0).contains(&scale) {
            return Err(invalid("scale is outside [0.1 - 2]".to_string()));
        }
        if !(paper_w_in > 0.0 && paper_h_in > 0.0) || margin_in.iter().any(|m| *m < 0.0) {
            return Err(invalid(
                "paper size must be positive and margins non-negative".to_string(),
            ));
        }
        if paper_w_in - margin_in[1] - margin_in[3] <= 0.0
            || paper_h_in - margin_in[0] - margin_in[2] <= 0.0
        {
            return Err(invalid("content area is empty".to_string()));
        }
        let page_ranges = match params.get("pageRanges").and_then(Value::as_str) {
            None => None,
            Some(ranges) if ranges.trim().is_empty() => None,
            Some(ranges) => Some(parse_page_ranges(ranges).map_err(invalid)?),
        };
        Ok(Self {
            paper_w_in,
            paper_h_in,
            margin_in,
            scale,
            page_ranges,
        })
    }

    /// CSS layout viewport for the printable box: 96 px per inch, divided by `scale`.
    fn layout_viewport(&self) -> (i64, i64) {
        let w = (self.paper_w_in - self.margin_in[1] - self.margin_in[3]) * 96.0 / self.scale;
        let h = (self.paper_h_in - self.margin_in[0] - self.margin_in[2]) * 96.0 / self.scale;
        (w.round().max(1.0) as i64, h.round().max(1.0) as i64)
    }

    fn paper(&self) -> crate::pdf_out::PageSize {
        crate::pdf_out::PageSize {
            width_pt: self.paper_w_in * 72.0,
            height_pt: self.paper_h_in * 72.0,
        }
    }

    fn margins(&self) -> crate::pdf_out::Margins {
        crate::pdf_out::Margins {
            top_pt: self.margin_in[0] * 72.0,
            right_pt: self.margin_in[1] * 72.0,
            bottom_pt: self.margin_in[2] * 72.0,
            left_pt: self.margin_in[3] * 72.0,
        }
    }
}

/// `"1-5, 8, 11-13"` (1-based, inclusive) to 0-based indices in request order.
fn parse_page_ranges(ranges: &str) -> Result<Vec<usize>, String> {
    const LIMIT: usize = crate::pdf_out::MAX_PAGES;
    let syntax = || format!("Page range syntax error: {ranges:?}");
    let mut pages = Vec::new();
    for part in ranges.split(',') {
        let part = part.trim();
        let (first, last) = match part.split_once('-') {
            Some((a, b)) => (a.trim(), b.trim()),
            None => (part, part),
        };
        let first: usize = first.parse().map_err(|_| syntax())?;
        let last: usize = last.parse().map_err(|_| syntax())?;
        if first == 0 || last < first || last > LIMIT {
            return Err(syntax());
        }
        pages.extend(first - 1..last);
        if pages.len() > LIMIT {
            return Err(syntax());
        }
    }
    Ok(pages)
}

#[cfg(test)]
mod print_to_pdf_tests {
    use super::*;

    #[test]
    fn defaults_are_letter_with_one_centimetre_margins() {
        let print = PrintOptions::from_params(&json!({})).unwrap();
        assert_eq!((print.paper_w_in, print.paper_h_in), (8.5, 11.0));
        assert_eq!(print.layout_viewport(), (740, 980));
        assert!(print.page_ranges.is_none());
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
        assert_eq!(print.paper().width_pt, 11.69 * 72.0);
        assert_eq!(print.layout_viewport(), (561, 397));
    }

    #[test]
    fn unsupported_options_and_bad_ranges_are_refused() {
        for params in [
            json!({ "displayHeaderFooter": true }),
            json!({ "preferCSSPageSize": true }),
            json!({ "transferMode": "ReturnAsStream" }),
            json!({ "scale": 3 }),
            json!({ "pageRanges": "3-1" }),
            json!({ "pageRanges": "0" }),
            json!({ "marginLeft": 5, "marginRight": 5 }),
        ] {
            let err = PrintOptions::from_params(&params).unwrap_err();
            assert_eq!(err.0, -32602, "{params}");
        }
        assert_eq!(parse_page_ranges("1-3, 5").unwrap(), vec![0, 1, 2, 4]);
    }
}
