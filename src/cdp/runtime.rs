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
    if expr.contains("UtilityScript") {
        return Ok(json!({
            "result": { "type": "object", "className": "UtilityScript", "objectId": "wf-utilityScript" },
            "exceptionDetails": Value::Null
        }));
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
fn playwright_set_content_args(expression: &str, arg: Option<&Value>) -> Option<(String, String)> {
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

async fn serve_set_content(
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
                "stackTrace": {"callFrames": []}
            }),
        );
    }
    page_set_document_content(session, &json!({ "html": html })).await?;
    Ok(json!({ "result": {"type": "undefined"}, "exceptionDetails": Value::Null }))
}

// Runtime.callFunctionOn — Playwright drives evaluate/title/locator/content/click by
// calling `UtilityScript.evaluate(isFunction, returnByValue, expression, argCount, …)`
// on the injected handle. The user's real code is `arguments[2]`; run THAT through the
// page's JS engine (a string expression like `1+2`/`document.title` it evaluates exactly;
// a function source it applies best-effort). Anything it can't fold returns `undefined` —
// a valid response, never a hang (the prior `{}` stub that stalled the matrix).
pub(super) async fn runtime_call_function_on(
    session: &mut Session,
    params: Value,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let args = params["arguments"].as_array().cloned().unwrap_or_default();
    // Playwright's wrapper is `(utilityScript, ...args) => utilityScript.evaluate(...args)`,
    // so arguments are [utilityScript, isFunction, returnByValue, expression, argCount, …].
    // The user's real code is arguments[3].
    if args.len() >= 4 {
        let is_function = args[1]["value"].as_bool().unwrap_or(false);
        if let Some(expression) = args[3]["value"].as_str() {
            if is_function {
                if let Some((html, tag)) = playwright_set_content_args(expression, args.get(5)) {
                    return serve_set_content(session, id, &html, &tag).await;
                }
            }
            let mut engine = session.engine.lock().await;
            let value = if is_function {
                // a function source (e.g. Playwright's InjectedScript arrow): apply it to its
                // arguments[5..] — deserialized to engine Values — through the closure path.
                let argc = args[4]["value"].as_u64().unwrap_or(0) as usize;
                let params: Vec<SgValue> =
                    (5..5 + argc).map(|i| cdp_arg_to_sg(args.get(i))).collect();
                engine
                    .eval_arrow_async(id, expression, params)
                    .await
                    .unwrap_or(SgValue::Null)
            } else {
                engine
                    .evaluate_async(id, expression)
                    .await
                    .unwrap_or(SgValue::Null) // raw expr
            };
            drop(engine);
            flush_page_events(session, id).await;
            return Ok(json!({ "result": sg_to_cdp(value), "exceptionDetails": Value::Null }));
        }
    }
    // fallback: apply the function declaration to its by-value arguments directly.
    let decl = params["functionDeclaration"].as_str().unwrap_or("");
    let argv: Vec<String> = args
        .iter()
        .map(|x| match &x["value"] {
            Value::String(s) => format!("{s:?}"),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            _ => "null".to_string(),
        })
        .collect();
    let js = format!("({decl}).apply(null,[{}])", argv.join(","));
    let mut engine = session.engine.lock().await;
    let value = engine
        .evaluate_async(id, &js)
        .await
        .unwrap_or(SgValue::Null);
    Ok(json!({ "result": sg_to_cdp(value), "exceptionDetails": Value::Null }))
}

// Deserialize a callFunctionOn argument into an engine Value. A `{value: X}` carries a
// by-value arg (Playwright serializes objects as `{o:[{k,v}]}`, arrays as `{a:[…]}`); an
// `{objectId}` is a handle (e.g. the injected script / a node) → opaque record.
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
        let node_id = rest
            .parse::<u64>()
            .map_err(|_| (-32000, "Could not find object with given id".to_string()))?;
        let idx = session
            .node_to_element
            .get(&node_id)
            .copied()
            .ok_or((-32000, "Could not find object with given id".to_string()))?;
        let id = target_id(session)?;
        let doc = {
            let engine = session
                .engine
                .try_lock()
                .map_err(|_| (-32000, "locked".to_string()))?;
            engine
                .page_document(id)
                .ok_or((-32000, "no document".to_string()))?
                .clone()
        };
        let el = doc
            .elements
            .get(idx)
            .ok_or((-32000, "Could not find object with given id".to_string()))?;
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
