use super::*;

// ─────────────────────────────────────────────────────────────────────────────
// §6. RUNTIME DOMAIN
// ─────────────────────────────────────────────────────────────────────────────

pub(super) async fn runtime_evaluate(
    session: &mut Session,
    params: Value,
) -> Result<Value, (i64, String)> {
    let expr = params["expression"]
        .as_str()
        .ok_or((-32602, "missing expression".to_string()))?;
    let id = target_id(session)?;
    // Playwright bootstraps by injecting its UtilityScript bundle via Runtime.evaluate,
    // expecting an object HANDLE back (then driving it with callFunctionOn — the user's
    // real code arrives as that call's `expression` argument). Don't run the minified ES
    // module; recognise it and hand back the handle. THIS is the wall that made every
    // evaluate/locator op fail with "context destroyed".
    if let Some((object_id, class)) = pw::glue::bootstrap_handle(expr) {
        // a frame's bootstrap objects are named for its page, so a later call on them reaches the frame
        let is_frame = session.engine.lock().await.frame_parent(id).is_some();
        let object_id = if is_frame { format!("{object_id}@{id}") } else { object_id.to_string() };
        return Ok(json!({
            "result": { "type": "object", "className": class, "objectId": object_id },
            "exceptionDetails": Value::Null
        }));
    }
    // The interpreter first: it evaluates ordinary page JavaScript (operators, closures, builtins, DOM property chains) and
    // returns proper RemoteObjects. The engine's lifter below is the fallback for the forms the interpreter lacks.
    if session.enabled_domains.has(&"Debugger".to_string()) {
        let sid = debugger::script_seen(session, id, expr, None, pw::script_parses(expr));
        // the script's statements get their lines, and the breakpoints set so far apply to it
        debugger::sync_breakpoints(session, id, sid as u32).await;
    }
    if let Some(r) = pw::glue::evaluate_native(session, id, expr, &params).await {
        return r;
    }
    let outcome = {
        let mut engine = session.engine.lock().await;
        engine.evaluate_async(id, expr).await
    };
    flush_page_events(session, id).await;
    // `awaitPromise` is accepted: the runtime has no pending promises, every value is settled.
    match outcome {
        Ok(value) => Ok(json!({ "result": sg_to_cdp(value), "exceptionDetails": Value::Null })),
        Err(message) => {
            let ctx = session.page_state(id).main_context.unwrap_or(0);
            let seq = {
                let st = session.page_state(id);
                st.exception_seq += 1;
                st.exception_seq
            };
            let url = session_url(session, id).await;
            let details = exception_details(seq, &message, ctx, &url);
            Ok(json!({ "result": details["exception"].clone(), "exceptionDetails": details }))
        }
    }
}

/// Playwright's `frame.setContent` evaluates `document.open(); console.debug(tag);
/// document.write(html); document.close();` in the utility world and then waits for the tag
/// on the console stream and a fresh `load`. The runtime has no `document.write`, so this one
/// known function is recognised by its source and served by `Page.setDocumentContent`'s path.
pub(super) fn playwright_set_content_args(
    expression: &str,
    arg: Option<&Value>,
) -> Option<(String, String)> {
    if !(expression.contains("document.open()")
        && expression.contains("document.write(")
        && expression.contains("document.close()"))
    {
        return None;
    }
    let fields = arg?.get("value")?.get("o")?.as_array()?;
    let field = |name: &str| {
        fields
            .iter()
            .find(|f| f["k"] == name)
            .and_then(|f| f["v"].as_str())
            .map(ToString::to_string)
    };
    Some((field("html")?, field("tag").unwrap_or_default()))
}

pub(super) async fn serve_set_content(
    session: &mut Session,
    id: u64,
    html: &str,
    tag: &str,
) -> Result<Value, (i64, String)> {
    let ctx = session.page_state(id).main_context.unwrap_or(0);
    if !tag.is_empty() {
        session.emit_event(
            "Runtime.consoleAPICalled",
            json!({
                "type": "debug",
                "args": [{"type": "string", "value": tag}],
                "executionContextId": ctx,
                "timestamp": epoch_millis(),
                "stackTrace": {"callFrames": [{"functionName": "", "scriptId": "0", "url": "", "lineNumber": 0, "columnNumber": 0}]}
            }),
        );
    }
    page_set_document_content(session, &json!({ "html": html })).await?;
    Ok(json!({ "result": {"type": "undefined"}, "exceptionDetails": Value::Null }))
}

// Runtime.callFunctionOn. Playwright wraps everything as `utilityScript.evaluate(...)`; any
// other function declaration (Puppeteer, DevTools) is run directly. Both are interpreted
// natively against the page's document (see `pw`); what that cannot run is an explicit error.
pub(super) async fn runtime_call_function_on(
    session: &mut Session,
    params: Value,
) -> Result<Value, (i64, String)> {
    let decl = params["functionDeclaration"].as_str().unwrap_or("");
    if decl.contains("utilityScript.evaluate") {
        pw::glue::playwright_call(session, params).await
    } else {
        pw::glue::direct_call(session, params).await
    }
}

// Deserialize a callFunctionOn argument into an engine Value. A `{value: X}` carries a
// by-value arg (Playwright serializes objects as `{o:[{k,v}]}`, arrays as `{a:[…]}`); an
// `{objectId}` is a handle (e.g. the injected script / a node) → opaque record.
#[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
pub(super) fn cdp_arg_to_sg(arg: Option<&Value>) -> SgValue {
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

// Runtime.getProperties — Playwright's property walk over a handle. Returns the known DOM
// properties of a `node:<idx>` handle (textContent, innerHTML, href, id, …) as named
// CDP `{name, value}` entries. An unknown / malformed `objectId` returns a CDP
// `(-32000, "Could not find object with given id")` error — the same shape Chromium
// emits for an object that has been collected or never existed. Returning an empty
// `result: []` here would look like a real "no properties" answer and silently mask a
// use-after-free or a stale handle; the empty result is reserved for the live-object
// case where the arena entry exists but has no own enumerable properties.
pub(super) async fn runtime_get_properties(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let object_id = params["objectId"]
        .as_str()
        .ok_or((-32602, "missing objectId".to_string()))?
        .to_string();
    if object_id.starts_with("wf-obj:") {
        return pw::glue::get_properties(session, &object_id, params["accessorPropertiesOnly"].as_bool().unwrap_or(false)).await;
    }
    // The injected UtilityScript handle holds the harness's own context; expose just enough
    // that a property chain on it doesn't blow up.
    if object_id == "wf-utilityScript" {
        return Ok(json!({
            "result": [
                {"name": "evaluate", "value": json!({"type": "function"})},
                {"name": "raf", "value": json!({"type": "function"})}
            ],
            "internalProperties": [],
            "exceptionDetails": Value::Null
        }));
    }
    // `node:<node_id>` — DOM element handle: surface the most-used read-only fields.
    // `<node_id>` is the Playwright node id we minted on `DOM.querySelector` /
    // `DOM.querySelectorAll` / `DOM.getDocument`; the actual element arena index lives in
    // `session.node_to_element`.
    if let Some(rest) = object_id.strip_prefix("node:") {
        let gone = || (-32000, "Could not find object with given id".to_string());
        let node_id = rest.parse::<u64>().map_err(|_| gone())?;
        let (page, node) = session.nodes.resolve(node_id).ok_or_else(gone)?;
        let NodeRef::Element(idx) = node else {
            return Err(gone());
        };
        let doc = {
            let engine = session.engine.lock().await;
            engine
                .page_document(page)
                .ok_or((-32000, "no document".to_string()))?
                .clone()
        };
        let el = doc.elements.get(idx).ok_or_else(gone)?;
        let mut entries = Vec::new();
        entries
            .push(json!({"name": "nodeName", "value": {"type": "string", "value": el.tag_name}}));
        entries.push(json!({"name": "tagName", "value": {"type": "string", "value": el.tag_name}}));
        entries.push(json!({"name": "textContent", "value": {"type": "string", "value": doc.inner_text(idx)}}));
        entries.push(
            json!({"name": "innerHTML", "value": {"type": "string", "value": doc.inner_html(idx)}}),
        );
        if let Some(href) = el.attr("href") {
            entries.push(json!({"name": "href", "value": {"type": "string", "value": href}}));
        }
        if let Some(id_attr) = el.id.as_deref() {
            entries.push(json!({"name": "id", "value": {"type": "string", "value": id_attr}}));
        }
        if let Some(class_attr) = el.attr("class") {
            entries.push(
                json!({"name": "className", "value": {"type": "string", "value": class_attr}}),
            );
        }
        return Ok(json!({
            "result": entries,
            "internalProperties": [],
            "exceptionDetails": Value::Null
        }));
    }
    // Unrecognised object id prefix — return a "no such object" error, not an empty list.
    // The empty list is reserved for the live-object case (see module doc above).
    Err((-32000, "Could not find object with given id".to_string()))
}

#[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
pub(super) fn json_to_sg(j: &Value) -> SgValue {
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

pub(super) fn sg_to_cdp(v: SgValue) -> Value {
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
pub(super) fn sg_to_value(v: SgValue) -> Value {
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
// WebMCP domain: the page's tools (`<form toolname>` and `navigator.modelContext`)
// ─────────────────────────────────────────────────────────────────────────────

type R = Result<Value, (i64, String)>;

/// Every tool the page exposes, as `{name, description, inputSchema}`: its declarative forms in
/// document order, then its imperative registrations in registration order.
async fn webmcp_tools_of(session: &Session, page: u64) -> Vec<Value> {
    let engine = session.engine.lock().await;
    let mut tools: Vec<Value> = engine
        .with_document(page, |doc| {
            crate::webmcp::declarative_tools(doc)
                .into_iter()
                .map(|tool| {
                    json!({
                        "name": tool.name,
                        "description": tool.description,
                        "inputSchema": tool.input_schema,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    tools.extend(crate::webmcp::list_imperative(&engine, page));
    tools
}

/// `WebMCP.enable` records the domain and emits `WebMCP.toolsUpdated` with the page's tools.
/// `WebMCP.disable` clears the record. Either returns an empty result.
pub(super) async fn webmcp_enable(session: &mut Session, enable: bool) -> R {
    if !enable {
        session.enabled_domains.put("WebMCP".into(), false);
        return Ok(empty());
    }
    session.enabled_domains.mark("WebMCP".into());
    let page = target_id(session)?;
    let tools = webmcp_tools_of(session, page).await;
    session.emit_event("WebMCP.toolsUpdated", json!({"tools": tools}));
    Ok(empty())
}

/// `WebMCP.listTools` answers `{tools}` for the current page.
pub(super) async fn webmcp_list_tools(session: &mut Session) -> R {
    let page = target_id(session)?;
    Ok(json!({"tools": webmcp_tools_of(session, page).await}))
}

/// `WebMCP.invokeTool {toolName, input?, submit?}` runs a tool on the page with the live
/// engine and returns its result. A declarative form is applied and, unless `submit` is false,
/// submitted; an imperative tool returns what its `execute` resolved to.
pub(super) async fn webmcp_invoke_tool(session: &mut Session, params: &Value) -> R {
    let page = target_id(session)?;
    let name = params["toolName"]
        .as_str()
        .ok_or((-32602, "missing toolName".to_string()))?;
    let input = params.get("input").cloned().unwrap_or_else(|| json!({}));
    let submit = params
        .get("submit")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let outcome = {
        let mut engine = session.engine.lock().await;
        crate::webmcp::invoke_tool(&mut engine, page, name, &input.to_string(), submit).await
    };
    flush_page_events(session, page).await;
    outcome.map_err(|message| (-32000, message))
}
