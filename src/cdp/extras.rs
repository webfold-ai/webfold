//! CDP methods beyond the core set that DevTools-style clients and the Lexbench/Kernel suites call: DOM editing, the
//! `Runtime` extras, `Page` search/history/close, `DOMStorage`, scroll gestures, and the shapes debugging/profiling
//! clients expect back from domains webfold does not implement (an empty profile, an empty coverage list).

use super::input::write_doc;
use super::*;

type R = Result<Value, (i64, String)>;

fn bad(m: &str) -> (i64, String) {
    (-32000, m.to_string())
}

fn missing(what: &str) -> (i64, String) {
    (-32602, format!("missing {what}"))
}

fn dom_enabled(session: &Session) -> bool {
    session.enabled_domains.has(&"DOM".to_string())
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

// ───────────────────────────── DOM editing ─────────────────────────────

pub(super) async fn dom_set_attribute_value(session: &mut Session, params: &Value) -> R {
    let (page, idx) = super::dom::element_param(session, params)?;
    let name = params["name"]
        .as_str()
        .ok_or_else(|| missing("name"))?
        .to_string();
    let value = params["value"].as_str().unwrap_or("").to_string();
    write_doc(session, page, |d| d.set_attribute(idx, &name, Some(&value))).await?;
    if dom_enabled(session) {
        session.emit_event(
            "DOM.attributeModified",
            json!({"nodeId": params["nodeId"], "name": name, "value": value}),
        );
    }
    Ok(empty())
}

pub(super) async fn dom_remove_attribute(session: &mut Session, params: &Value) -> R {
    let (page, idx) = super::dom::element_param(session, params)?;
    let name = params["name"]
        .as_str()
        .ok_or_else(|| missing("name"))?
        .to_string();
    write_doc(session, page, |d| d.set_attribute(idx, &name, None)).await?;
    if dom_enabled(session) {
        session.emit_event(
            "DOM.attributeRemoved",
            json!({"nodeId": params["nodeId"], "name": name}),
        );
    }
    Ok(empty())
}

/// `name`, `name=value`, `name="value"`, `name='value'`, separated by white space.
fn parse_attribute_text(text: &str) -> Vec<(String, String)> {
    let c: Vec<char> = text.chars().collect();
    let (mut i, mut out) = (0, Vec::new());
    while i < c.len() {
        while i < c.len() && c[i].is_whitespace() {
            i += 1;
        }
        let start = i;
        while i < c.len() && !c[i].is_whitespace() && c[i] != '=' {
            i += 1;
        }
        let name: String = c[start..i].iter().collect();
        if name.is_empty() {
            i += 1;
            continue;
        }
        let mut value = String::new();
        if i < c.len() && c[i] == '=' {
            i += 1;
            if i < c.len() && (c[i] == '"' || c[i] == '\'') {
                let q = c[i];
                i += 1;
                while i < c.len() && c[i] != q {
                    value.push(c[i]);
                    i += 1;
                }
                i += 1;
            } else {
                while i < c.len() && !c[i].is_whitespace() {
                    value.push(c[i]);
                    i += 1;
                }
            }
        }
        out.push((name, value));
    }
    out
}

pub(super) async fn dom_set_attributes_as_text(session: &mut Session, params: &Value) -> R {
    let (page, idx) = super::dom::element_param(session, params)?;
    let text = params["text"]
        .as_str()
        .ok_or_else(|| missing("text"))?
        .to_string();
    let replace = params["name"].as_str().map(ToString::to_string);
    let attrs = parse_attribute_text(&text);
    let applied = attrs.clone();
    write_doc(session, page, move |d| {
        if let Some(old) = replace {
            d.set_attribute(idx, &old, None);
        }
        for (k, v) in &applied {
            d.set_attribute(idx, k, Some(v));
        }
    })
    .await?;
    if dom_enabled(session) {
        for (k, v) in attrs {
            session.emit_event(
                "DOM.attributeModified",
                json!({"nodeId": params["nodeId"], "name": k, "value": v}),
            );
        }
    }
    Ok(empty())
}

// ───────────────────────────── ServiceWorker ─────────────────────────────

fn sw_registration_json(id: &str, scope: &str) -> Value {
    json!({"registrationId": id, "scopeURL": scope, "isDeleted": false})
}

fn sw_version_json(id: &str, script: &str, running: bool) -> Value {
    json!({
        "versionId": id, "registrationId": id, "scriptURL": script,
        "runningStatus": if running { "running" } else { "stopped" }, "status": "activated",
        "scriptLastModified": 0, "scriptResponseTime": 0, "controlledClients": [], "targetId": Value::Null,
    })
}

/// Tell a `ServiceWorker.enable`d client what is registered.
pub(super) async fn sw_announce(session: &mut Session) {
    if !session.enabled_domains.has(&"ServiceWorker".to_string()) {
        return;
    }
    let Ok(page) = target_id(session) else { return };
    let list = session.engine.lock().await.sw_list(page);
    if list.is_empty() {
        return;
    }
    let regs: Vec<Value> = list
        .iter()
        .map(|(id, scope, _, _)| sw_registration_json(id, scope))
        .collect();
    let versions: Vec<Value> = list
        .iter()
        .map(|(id, _, script, running)| sw_version_json(id, script, *running))
        .collect();
    session.emit_event(
        "ServiceWorker.workerRegistrationUpdated",
        json!({"registrations": regs}),
    );
    session.emit_event(
        "ServiceWorker.workerVersionUpdated",
        json!({"versions": versions}),
    );
}

pub(super) async fn sw_enable(session: &mut Session) -> R {
    session.enabled_domains.mark("ServiceWorker".into());
    sw_announce(session).await;
    Ok(empty())
}

async fn sw_target(session: &mut Session, params: &Value) -> Result<(u64, usize), (i64, String)> {
    let page = target_id(session)?;
    let engine = session.engine.lock().await;
    let idx = match params["registrationId"].as_str() {
        Some(id) => engine.sw_by_id(page, id),
        None => params["scopeURL"]
            .as_str()
            .and_then(|scope| engine.sw_by_id(page, &super::sw_registration_id(scope))),
    };
    idx.map(|i| (page, i)).ok_or((
        -32000,
        "No registration for the given id or scope".to_string(),
    ))
}

/// `ServiceWorker.deliverPushMessage`: a `push` event with `data` in the worker.
pub(super) async fn sw_deliver_push(session: &mut Session, params: &Value) -> R {
    let (page, idx) = sw_target(session, params).await?;
    let data = params["data"].as_str().unwrap_or("").to_string();
    pw::glue::sw_event(
        session,
        page,
        idx,
        "push",
        vec![("data", crate::cdp::Js::Str(data))],
    )
    .await
    .map_err(|e| (-32000, e))?;
    Ok(empty())
}

/// `ServiceWorker.dispatchSyncEvent` / `dispatchPeriodicSyncEvent`.
pub(super) async fn sw_dispatch_sync(session: &mut Session, params: &Value, periodic: bool) -> R {
    let (page, idx) = sw_target(session, params).await?;
    let tag = params["tag"].as_str().unwrap_or("").to_string();
    let last = params["lastChance"].as_bool().unwrap_or(false);
    let kind = if periodic { "periodicsync" } else { "sync" };
    pw::glue::sw_event(
        session,
        page,
        idx,
        kind,
        vec![
            ("tag", crate::cdp::Js::Str(tag)),
            ("lastChance", crate::cdp::Js::Bool(last)),
        ],
    )
    .await
    .map_err(|e| (-32000, e))?;
    Ok(empty())
}

pub(super) async fn sw_unregister(session: &mut Session, params: &Value) -> R {
    let page = target_id(session)?;
    let scope = params["scopeURL"]
        .as_str()
        .ok_or_else(|| missing("scopeURL"))?
        .to_string();
    let id = super::sw_registration_id(&scope);
    let removed = session.engine.lock().await.sw_remove(page, &scope);
    if removed {
        session.emit_event("ServiceWorker.workerRegistrationUpdated", json!({"registrations": [{"registrationId": id, "scopeURL": scope, "isDeleted": true}]}));
    }
    Ok(empty())
}

/// `ServiceWorker.stopWorker` / `stopAllWorkers`: the worker's world is dropped; it starts again when needed.
pub(super) async fn sw_stop(session: &mut Session, params: &Value, all: bool) -> R {
    let page = target_id(session)?;
    if all {
        let n = session.engine.lock().await.sw_list(page).len();
        for i in 0..n {
            session.engine.lock().await.sw_stop(i);
        }
    } else {
        let (_, idx) = sw_target(session, params).await?;
        session.engine.lock().await.sw_stop(idx);
    }
    sw_announce(session).await;
    Ok(empty())
}

/// `Network.setBypassServiceWorker`: this page's requests skip its service worker.
pub(super) async fn network_set_bypass_service_worker(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let on = params["bypass"]
        .as_bool()
        .ok_or_else(|| missing("bypass"))?;
    session.engine.lock().await.set_sw_bypass(id, on);
    Ok(empty())
}

/// `Page.setBypassCSP`: the page's Content-Security-Policy is not enforced (for the documents loaded from now on).
pub(super) async fn page_set_bypass_csp(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let on = params["enabled"]
        .as_bool()
        .ok_or_else(|| missing("enabled"))?;
    session.engine.lock().await.set_bypass_csp(id, on);
    Ok(empty())
}

pub(super) async fn dom_set_node_value(session: &mut Session, params: &Value) -> R {
    let (page, node) = super::dom::node_param(session, params)?;
    let value = params["value"]
        .as_str()
        .ok_or_else(|| missing("value"))?
        .to_string();
    let NodeRef::Text(t) = node else {
        return Err(bad("Can only set value of text nodes."));
    };
    write_doc(session, page, move |d| {
        if let Some(n) = d.nodes.get_mut(t) {
            n.node_value = value;
        }
    })
    .await?;
    Ok(empty())
}

pub(super) async fn dom_remove_node(session: &mut Session, params: &Value) -> R {
    let (page, idx) = super::dom::element_param(session, params)?;
    let parent = write_doc(session, page, |d| {
        let parent = d.elements.get(idx).and_then(|e| e.node.parent);
        parent.map(|p| (p, d.remove_child(p, idx)))
    })
    .await?
    .ok_or_else(|| bad("Cannot remove a node without a parent"))?;
    if dom_enabled(session) && parent.1 {
        let pid = session.nodes.id_for(page, NodeRef::Element(parent.0));
        session.emit_event(
            "DOM.childNodeRemoved",
            json!({"parentNodeId": pid, "nodeId": params["nodeId"]}),
        );
    }
    Ok(empty())
}

pub(super) async fn dom_move_to(session: &mut Session, params: &Value) -> R {
    let (page, idx) = super::dom::element_param(session, params)?;
    let target = {
        let t = json!({"nodeId": params["targetNodeId"]});
        super::dom::element_param(session, &t)?.1
    };
    if target == idx {
        return Err(bad("Cannot move a node into itself"));
    }
    write_doc(session, page, |d| {
        if let Some(p) = d.elements.get(idx).and_then(|e| e.node.parent) {
            d.remove_child(p, idx);
        }
        d.append_child(target, idx);
    })
    .await?;
    let id = session.nodes.id_for(page, NodeRef::Element(idx));
    Ok(json!({"nodeId": id}))
}

pub(super) async fn dom_set_node_name(session: &mut Session, params: &Value) -> R {
    let (page, idx) = super::dom::element_param(session, params)?;
    let name = params["name"]
        .as_str()
        .ok_or_else(|| missing("name"))?
        .to_string();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(bad("Invalid node name"));
    }
    write_doc(session, page, |d| {
        if let Some(e) = d.elements.get_mut(idx) {
            e.tag_name = name.to_ascii_lowercase();
        }
    })
    .await?;
    let id = session.nodes.id_for(page, NodeRef::Element(idx));
    Ok(json!({"nodeId": id}))
}

pub(super) async fn dom_set_outer_html(session: &mut Session, params: &Value) -> R {
    let (page, idx) = super::dom::element_param(session, params)?;
    let html = params["outerHTML"]
        .as_str()
        .ok_or_else(|| missing("outerHTML"))?
        .to_string();
    let url = session_url(session, page).await;
    let done = write_doc(session, page, |d| {
        crate::engine::replace_with_html(d, idx, &html, &url)
    })
    .await?;
    if done {
        Ok(empty())
    } else {
        Err(bad("Cannot set outerHTML on a node without a parent"))
    }
}

/// `DOM.requestNode`: the node id for a remote object that is a node.
pub(super) async fn dom_request_node(session: &mut Session, params: &Value) -> R {
    let object_id = params["objectId"]
        .as_str()
        .ok_or_else(|| missing("objectId"))?;
    let n = object_id
        .strip_prefix("node:")
        .and_then(|n| n.parse::<u64>().ok())
        .filter(|n| session.nodes.resolve(*n).is_some())
        .ok_or_else(|| bad("Could not find node with given id"))?;
    Ok(json!({"nodeId": n}))
}

// ───────────────────────────── Runtime ─────────────────────────────

/// `Runtime.awaitPromise`: every value the runtime holds is already settled, so the promise's value is the handle's.
pub(super) async fn runtime_await_promise(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let object_id = params["promiseObjectId"]
        .as_str()
        .ok_or_else(|| missing("promiseObjectId"))?;
    let by_value = params["returnByValue"].as_bool().unwrap_or(false);
    pw::glue::render_handle(session, id, object_id, by_value).await
}

pub(super) async fn runtime_compile_script(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let expr = params["expression"]
        .as_str()
        .ok_or_else(|| missing("expression"))?
        .to_string();
    let st = session.page_state(id);
    st.compiled_scripts.push(expr);
    Ok(json!({"scriptId": format!("wf-script-{}", st.compiled_scripts.len())}))
}

pub(super) async fn runtime_run_script(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let sid = params["scriptId"]
        .as_str()
        .ok_or_else(|| missing("scriptId"))?;
    let n = sid
        .strip_prefix("wf-script-")
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|n| *n >= 1)
        .ok_or_else(|| bad("Script not found"))?;
    let expr = session
        .page_state(id)
        .compiled_scripts
        .get(n - 1)
        .cloned()
        .ok_or_else(|| bad("Script not found"))?;
    let mut p = params.clone();
    p["expression"] = json!(expr);
    super::runtime::runtime_evaluate(session, p).await
}

pub(super) async fn runtime_global_lexical_scope_names(session: &mut Session) -> R {
    let id = target_id(session)?;
    let mut names: Vec<String> = session.engine.lock().await.world_global_names(id);
    names.sort();
    Ok(json!({"names": names}))
}

pub(super) async fn runtime_query_objects(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    params["prototypeObjectId"]
        .as_str()
        .ok_or_else(|| missing("prototypeObjectId"))?;
    pw::glue::empty_array_handle(session, id).await
}

// ───────────────────────────── Page / Browser / Target ─────────────────────────────

pub(super) async fn page_search_in_resource(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let query = params["query"]
        .as_str()
        .ok_or_else(|| missing("query"))?
        .to_string();
    let case_sensitive = params["caseSensitive"].as_bool().unwrap_or(false);
    let is_regex = params["isRegex"].as_bool().unwrap_or(false);
    let html = session
        .engine
        .lock()
        .await
        .with_document(id, |d| d.serialize_html())
        .ok_or_else(|| bad("no document"))?;
    let matcher: Box<dyn Fn(&str) -> bool> = if is_regex {
        let re = apeiron::map::hashtrinity::tregex::Regex::new(&query)
            .map_err(|e| bad(&format!("Invalid regular expression: {e}")))?;
        Box::new(move |l: &str| re.is_match(l.as_bytes()))
    } else if case_sensitive {
        Box::new(move |l: &str| l.contains(&query))
    } else {
        let q = query.to_lowercase();
        Box::new(move |l: &str| l.to_lowercase().contains(&q))
    };
    let result: Vec<Value> = html
        .lines()
        .enumerate()
        .filter(|(_, l)| matcher(l))
        .map(|(n, l)| json!({"lineNumber": n, "lineContent": l}))
        .collect();
    Ok(json!({"result": result}))
}

pub(super) async fn page_reset_navigation_history(session: &mut Session) -> R {
    let id = target_id(session)?;
    session.engine.lock().await.reset_history(id);
    Ok(empty())
}

pub(super) async fn page_close(session: &mut Session) -> R {
    let id = target_id(session)?;
    super::target::retire_target(session, id).await;
    Ok(empty())
}

pub(super) fn browser_get_command_line() -> R {
    Ok(json!({"arguments": ["webfold", "headless", "serve"]}))
}

pub(super) async fn browser_set_permission(session: &mut Session, params: &Value) -> R {
    let name = params["permission"]["name"]
        .as_str()
        .ok_or_else(|| missing("permission"))?
        .to_string();
    let setting = params["setting"]
        .as_str()
        .ok_or_else(|| missing("setting"))?;
    let origin = params["origin"]
        .as_str()
        .filter(|o| !o.is_empty())
        .unwrap_or("*")
        .to_string();
    let ctx = params["browserContextId"]
        .as_str()
        .unwrap_or("default")
        .to_string();
    if !session.contexts.contains_key(&ctx) {
        return Err(bad("Failed to find browser context with given id"));
    }
    if let Some(c) = session.contexts.get_mut(&ctx) {
        let entry = c.permissions.entry(origin).or_default();
        match setting {
            "granted" => {
                entry.retain(|p| *p != format!("!{name}"));
                if !entry.contains(&name) {
                    entry.push(name);
                }
            }
            "denied" => {
                entry.retain(|p| p != &name);
                if !entry.contains(&format!("!{name}")) {
                    entry.push(format!("!{name}"));
                }
            }
            "prompt" => entry.retain(|p| p != &name && *p != format!("!{name}")),
            other => return Err(bad(&format!("Unknown permission setting: {other}"))),
        }
    }
    super::target::refresh_context_pages(session, &ctx).await;
    Ok(empty())
}

/// `Schema.getDomains`: the domains this server answers methods for.
pub(super) fn schema_get_domains() -> R {
    let mut names: Vec<&str> = caps::IMPLEMENTED
        .iter()
        .chain(caps::NOOP.iter())
        .filter_map(|m| m.split_once('.').map(|(d, _)| d))
        .filter(|d| *d != "webfold")
        .collect();
    names.sort_unstable();
    names.dedup();
    let domains: Vec<Value> = names
        .into_iter()
        .map(|n| json!({"name": n, "version": "1.3"}))
        .collect();
    Ok(json!({"domains": domains}))
}

pub(super) fn target_attach_to_browser_target(session: &mut Session) -> R {
    session.browser_attached = true;
    Ok(json!({"sessionId": BROWSER_SESSION}))
}

/// The one session `Target.attachToBrowserTarget` hands out: commands on it run at browser level.
pub(super) const BROWSER_SESSION: &str = "WFS-browser";

// ───────────────────────────── Input / DOMStorage ─────────────────────────────

pub(super) async fn input_synthesize_scroll_gesture(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    // CDP distances are positive for up/left; the page scrolls the other way.
    let dx = params["xDistance"].as_f64().unwrap_or(0.0);
    let dy = params["yDistance"].as_f64().unwrap_or(0.0);
    let st = session.page_state(id);
    st.scroll_x = (st.scroll_x - dx as i64).max(0);
    st.scroll_y = (st.scroll_y - dy as i64).max(0);
    super::emulation::push_env(session, id).await;
    Ok(empty())
}

fn storage_area(params: &Value) -> Result<bool, (i64, String)> {
    params["storageId"]["isLocalStorage"]
        .as_bool()
        .ok_or_else(|| missing("storageId"))
}

pub(super) async fn dom_storage_get_items(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let local = storage_area(params)?;
    let items = session.engine.lock().await.storage_items(id, local);
    let entries: Vec<Value> = items.into_iter().map(|(k, v)| json!([k, v])).collect();
    Ok(json!({"entries": entries}))
}

pub(super) async fn dom_storage_set_item(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let local = storage_area(params)?;
    let key = params["key"].as_str().ok_or_else(|| missing("key"))?;
    let value = params["value"].as_str().unwrap_or("");
    session
        .engine
        .lock()
        .await
        .storage_set(id, local, key, Some(value));
    Ok(empty())
}

pub(super) async fn dom_storage_remove_item(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let local = storage_area(params)?;
    let key = params["key"].as_str().ok_or_else(|| missing("key"))?;
    session
        .engine
        .lock()
        .await
        .storage_set(id, local, key, None);
    Ok(empty())
}

pub(super) async fn dom_storage_clear(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let local = storage_area(params)?;
    session.engine.lock().await.storage_set(id, local, "", None);
    Ok(empty())
}

// ───────────────── shapes for domains webfold acknowledges but does not implement ─────────────────

pub(super) fn profiler_start_precise_coverage() -> R {
    Ok(json!({"timestamp": now_ms() / 1000.0}))
}

pub(super) fn profiler_take_precise_coverage() -> R {
    Ok(json!({"result": [], "timestamp": now_ms() / 1000.0}))
}

pub(super) fn profiler_best_effort_coverage() -> R {
    Ok(json!({"result": []}))
}

pub(super) async fn profiler_start(session: &mut Session) -> R {
    let id = target_id(session)?;
    pw::glue::profile_control(session, id, true).await;
    Ok(empty())
}

pub(super) async fn profiler_stop(session: &mut Session) -> R {
    let id = target_id(session)?;
    let profile = pw::glue::profile_control(session, id, false)
        .await
        .ok_or((-32000, "Profiler is not started".to_string()))?;
    Ok(json!({"profile": profile}))
}

// ───────────────────────────── Tracing ─────────────────────────────

/// `Tracing.start`: from now on the commands the client sends are recorded as trace events.
pub(super) fn tracing_start(session: &mut Session, params: &Value) -> R {
    if session.trace.is_some() {
        return Err((-32000, "Tracing is already started".to_string()));
    }
    let stream = params["transferMode"].as_str() == Some("ReturnAsStream");
    session.trace = Some(crate::cdp::session::Trace {
        events: Vec::new(),
        started: std::time::Instant::now(),
        stream,
    });
    Ok(empty())
}

/// A command ran for `us` microseconds: a trace event while tracing.
pub(super) fn trace_command(session: &mut Session, method: &str, us: u64) {
    let Some(t) = session.trace.as_mut() else {
        return;
    };
    if t.events.len() >= 20_000 {
        return;
    }
    let end = t.started.elapsed().as_micros() as u64;
    let name = match method {
        "Runtime.evaluate" | "Runtime.callFunctionOn" => "EvaluateScript",
        "Page.navigate" | "Page.reload" => "Navigation",
        m => m,
    };
    t.events.push(json!({"ph": "X", "cat": "devtools.timeline", "name": name, "pid": 1, "tid": 1, "ts": end.saturating_sub(us), "dur": us, "args": {"method": method}}));
}

/// `Tracing.end`: the trace goes to the client as `Tracing.dataCollected` (or a stream), then `Tracing.tracingComplete`.
pub(super) fn tracing_end(session: &mut Session) -> R {
    let t = session
        .trace
        .take()
        .ok_or((-32000, "Tracing is not started".to_string()))?;
    let mut events = vec![
        json!({"ph": "M", "cat": "__metadata", "name": "process_name", "pid": 1, "tid": 0, "ts": 0, "args": {"name": "Browser"}}),
        json!({"ph": "M", "cat": "__metadata", "name": "thread_name", "pid": 1, "tid": 1, "ts": 0, "args": {"name": "CrRendererMain"}}),
    ];
    events.extend(t.events);
    let mut complete = json!({"dataLossOccurred": false});
    if t.stream {
        let text = serde_json::to_string(&events).unwrap_or_default();
        complete["stream"] = json!(new_stream(session, text.into_bytes()));
        complete["traceFormat"] = json!("json");
        complete["streamCompression"] = json!("none");
    } else {
        session.emit_event("Tracing.dataCollected", json!({"value": events}));
    }
    session.emit_event("Tracing.tracingComplete", complete);
    Ok(empty())
}

pub(super) fn debugger_set_instrumentation_breakpoint(params: &Value) -> R {
    Ok(
        json!({"breakpointId": format!("wf-instr:{}", params["instrumentation"].as_str().unwrap_or(""))}),
    )
}

pub(super) async fn dom_debugger_get_event_listeners(session: &mut Session, params: &Value) -> R {
    let object_id = params["objectId"]
        .as_str()
        .ok_or_else(|| missing("objectId"))?
        .to_string();
    pw::glue::event_listeners(session, &object_id).await
}

/// `Page.getAppManifest`: the page's `<link rel="manifest">`, fetched and parsed; without one Chrome answers with the
/// manifest every page implicitly has (scope = the page's directory).
pub(super) async fn page_get_app_manifest(session: &mut Session) -> R {
    let id = target_id(session)?;
    let page_url = session_url(session, id).await;
    let doc_href = session.engine.lock().await.with_document(id, |d| {
        d.elements
            .iter()
            .find(|e| {
                e.tag_name.eq_ignore_ascii_case("link")
                    && e.attributes.iter().any(|(k, v)| {
                        k.as_ref() as &str == "rel"
                            && v.split_whitespace()
                                .any(|t| t.eq_ignore_ascii_case("manifest"))
                    })
            })
            .and_then(|e| {
                e.attributes
                    .iter()
                    .find(|(k, _)| k.as_ref() as &str == "href")
                    .map(|(_, v)| v.to_string())
            })
    });
    let dir = |u: &str| {
        let no_query = u.split(['?', '#']).next().unwrap_or(u);
        match no_query.rfind('/') {
            Some(i)
                if no_query[..i].contains("://") && i > no_query.find("://").unwrap_or(0) + 2 =>
            {
                no_query[..=i].to_string()
            }
            _ => format!("{no_query}/"),
        }
    };
    let default = |url: String, data: String, errors: Vec<Value>| {
        let scope = dir(&page_url);
        json!({
            "url": url, "data": data, "errors": errors,
            "manifest": {"display": "kUndefined", "id": page_url, "orientation": "DEFAULT", "preferRelatedApplications": false, "scope": scope, "startUrl": page_url},
            "parsed": {"scope": scope},
        })
    };
    let Some(href) = doc_href.flatten() else {
        return Ok(default(String::new(), String::new(), vec![]));
    };
    let manifest_url = super::input::resolve_url(&page_url, &href);
    pw::glue::net_begin(session, id).await;
    let req = SubReq {
        url: manifest_url.clone(),
        method: "GET".into(),
        headers: Vec::new(),
        body: None,
        credentials: Credentials::SameOrigin,
        redirect: RedirectMode::Follow,
        referrer: page_url.clone(),
        resource_type: "Manifest",
    };
    let fetched = session.engine.lock().await.net_fetch(&req);
    let _ = session.engine.lock().await.take_net_ctx();
    let Ok(f) = fetched else {
        return Ok(default(
            manifest_url,
            String::new(),
            vec![
                json!({"message": "Manifest could not be fetched.", "critical": true, "line": 0, "column": 0}),
            ],
        ));
    };
    let text = String::from_utf8_lossy(&f.body).into_owned();
    let Ok(m) = serde_json::from_str::<Value>(&text) else {
        return Ok(default(
            manifest_url,
            text,
            vec![
                json!({"message": "Manifest is not valid JSON.", "critical": true, "line": 1, "column": 1}),
            ],
        ));
    };
    let start_url = m["start_url"].as_str().map_or_else(
        || page_url.clone(),
        |s| super::input::resolve_url(&manifest_url, s),
    );
    let scope = m["scope"].as_str().map_or_else(
        || dir(&start_url),
        |s| super::input::resolve_url(&manifest_url, s),
    );
    let mut parsed = serde_json::Map::new();
    parsed.insert("scope".into(), json!(scope));
    for k in ["name", "short_name"] {
        if let Some(s) = m[k].as_str() {
            parsed.insert(
                if k == "name" {
                    "name".into()
                } else {
                    "shortName".into()
                },
                json!(s),
            );
        }
    }
    parsed.insert("startUrl".into(), json!(start_url));
    Ok(json!({"url": manifest_url, "data": text, "errors": [], "manifest": m, "parsed": parsed}))
}

// ───────────────────────────── IO and Network.loadNetworkResource ─────────────────────────────

pub(super) fn new_stream(session: &mut Session, bytes: Vec<u8>) -> String {
    let handle = format!("io-{}", session.next_node_id());
    session.streams.insert(handle.clone(), (bytes, 0));
    handle
}

pub(super) async fn network_load_network_resource(session: &mut Session, params: &Value) -> R {
    let id = target_id(session)?;
    let url = params["url"]
        .as_str()
        .ok_or_else(|| missing("url"))?
        .to_string();
    let include_credentials = params["options"]["includeCredentials"]
        .as_bool()
        .unwrap_or(false);
    pw::glue::net_begin(session, id).await;
    let req = SubReq {
        url: url.clone(),
        method: "GET".into(),
        headers: Vec::new(),
        body: None,
        credentials: if include_credentials {
            Credentials::Include
        } else {
            Credentials::Omit
        },
        redirect: RedirectMode::Follow,
        referrer: session_url(session, id).await,
        resource_type: "Other",
    };
    let fetched = session.engine.lock().await.net_fetch(&req);
    // this load is not one of the page's requests: nothing is announced for it
    let _ = session.engine.lock().await.take_net_ctx();
    Ok(match fetched {
        Ok(f) => {
            let stream = new_stream(session, f.body.clone());
            let headers: serde_json::Map<String, Value> = f
                .headers
                .iter()
                .map(|(k, v)| (k.clone(), json!(v)))
                .collect();
            json!({"resource": {"success": true, "stream": stream, "httpStatusCode": f.status, "headers": headers}})
        }
        Err(e) => json!({"resource": {"success": false, "netError": -2, "netErrorName": e}}),
    })
}

pub(super) fn io_read(session: &mut Session, params: &Value) -> R {
    let handle = params["handle"].as_str().ok_or_else(|| missing("handle"))?;
    let (bytes, pos) = session
        .streams
        .get_mut(handle)
        .ok_or((-32602, "Invalid stream handle".to_string()))?;
    if let Some(off) = params["offset"].as_u64() {
        *pos = (off as usize).min(bytes.len());
    }
    let size = params["size"].as_u64().map_or(usize::MAX, |s| s as usize);
    let end = pos.saturating_add(size).min(bytes.len());
    let chunk = bytes[*pos..end].to_vec();
    *pos = end;
    let eof = *pos >= bytes.len();
    Ok(match String::from_utf8(chunk.clone()) {
        Ok(text) => json!({"data": text, "eof": eof, "base64Encoded": false}),
        Err(_) => {
            json!({"data": crate::cdp::pw::base64(&chunk), "eof": eof, "base64Encoded": true})
        }
    })
}

pub(super) fn io_close(session: &mut Session, params: &Value) -> R {
    let handle = params["handle"].as_str().ok_or_else(|| missing("handle"))?;
    session.streams.remove(handle);
    Ok(empty())
}

pub(super) async fn io_resolve_blob(session: &mut Session, params: &Value) -> R {
    let _object = params["objectId"]
        .as_str()
        .ok_or_else(|| missing("objectId"))?;
    Ok(
        json!({"uuid": format!("{:032x}", u128::from(session.next_node_id()) ^ 0xB10B_B10B_B10B_B10B)}),
    )
}
