//! The CDP side of the injected-script interpreter: decoding `Runtime.callFunctionOn`
//! arguments, the remote-object handle registry, and encoding results.

use super::{describe, parse_wire, run, to_plain, to_wire, Effects, Env, Failure, Handle, Js};
use crate::cdp::*;
use serde_json::{json, Value};

type R = Result<Value, (i64, String)>;

const UTILITY_ID: &str = "wf-utilityScript";
const INJECTED_ID: &str = "wf-injected";
const PUPPETEER_ID: &str = "wf-puppeteerUtil";
const WINDOW_ID: &str = "wf-window";

/// The handle `Runtime.evaluate` returns for one of the client's bootstrap scripts, if `expr`
/// is one: Playwright's `UtilityScript` / `InjectedScript` constructors, Puppeteer's util.
pub(in crate::cdp) fn bootstrap_handle(expr: &str) -> Option<(&'static str, &'static str)> {
    if expr.contains("new (module.exports.InjectedScript())") {
        Some((INJECTED_ID, "InjectedScript"))
    } else if expr.contains("new (module.exports.UtilityScript())") {
        Some((UTILITY_ID, "UtilityScript"))
    } else if expr.contains("sourceURL=pptr:internal") && expr.contains("module.exports.default") {
        Some((PUPPETEER_ID, "PuppeteerUtil"))
    } else {
        None
    }
}

/// The error for an object id that belongs to another page (Chrome: the argument is from a
/// different JavaScript world).
fn other_world() -> (i64, String) {
    (
        -32000,
        "Argument should belong to the same JavaScript world as target object".to_string(),
    )
}

/// Resolve an object id for a call on `page`. Page-bound ids (`node:*`, `wf-obj:*`) only
/// resolve on the page that minted them.
fn resolve_object(session: &Session, object_id: &str, page: u64) -> Result<Js, (i64, String)> {
    let gone = || (-32000, "Could not find object with given id".to_string());
    match object_id {
        UTILITY_ID => Ok(Js::Utility),
        INJECTED_ID => Ok(Js::Injected),
        PUPPETEER_ID => Ok(Js::PuppeteerUtil),
        WINDOW_ID => Ok(Js::Window),
        other => {
            if let Some(n) = other
                .strip_prefix("node:")
                .and_then(|n| n.parse::<u64>().ok())
            {
                return match session.nodes.resolve(n) {
                    Some((owner, _)) if owner != page => Err(other_world()),
                    Some((_, NodeRef::Element(i))) => Ok(Js::Element(i)),
                    Some((_, NodeRef::Document)) => Ok(Js::Document),
                    _ => Err(gone()),
                };
            }
            match session.pw_handles.get(other) {
                Some(h) if h.page != page => Err(other_world()),
                Some(h) => Ok(h.value.clone()),
                None => Err(gone()),
            }
        }
    }
}

/// Most live objects a connection may hold by handle before the client must release some.
const MAX_LIVE_HANDLES: usize = 50_000;

fn object_id_for(
    session: &mut Session,
    page: u64,
    j: &Js,
    group: Option<&str>,
) -> Result<String, (i64, String)> {
    Ok(match j {
        Js::Element(i) => format!("node:{}", session.nodes.id_for(page, NodeRef::Element(*i))),
        Js::Document => format!("node:{}", session.nodes.id_for(page, NodeRef::Document)),
        Js::Window => WINDOW_ID.to_string(),
        Js::Injected => INJECTED_ID.to_string(),
        Js::PuppeteerUtil => PUPPETEER_ID.to_string(),
        Js::Utility => UTILITY_ID.to_string(),
        other => {
            if session.pw_handles.len() >= MAX_LIVE_HANDLES {
                return Err((
                    -32000,
                    format!(
                        "Too many live object handles ({MAX_LIVE_HANDLES}): release some with Runtime.releaseObject"
                    ),
                ));
            }
            session.pw_seq += 1;
            let key = format!("wf-obj:{}", session.pw_seq);
            session.pw_handles.insert(
                key.clone(),
                Handle {
                    page,
                    value: other.clone(),
                    group: group.map(ToString::to_string),
                },
            );
            key
        }
    })
}

/// `Runtime.releaseObject`: drop one handle. Ids that name page nodes or fixed helpers are
/// accepted and ignored (their lifetime is the page's).
pub(in crate::cdp) fn release_object(session: &mut Session, params: &Value) -> R {
    let id = params["objectId"]
        .as_str()
        .ok_or((-32602, "missing objectId".to_string()))?;
    session.pw_handles.remove(id);
    Ok(json!({}))
}

/// `Runtime.releaseObjectGroup`: drop every handle created with that `objectGroup`.
pub(in crate::cdp) fn release_object_group(session: &mut Session, params: &Value) -> R {
    let group = params["objectGroup"]
        .as_str()
        .ok_or((-32602, "missing objectGroup".to_string()))?;
    session
        .pw_handles
        .retain(|_, h| h.group.as_deref() != Some(group));
    Ok(json!({}))
}

/// `webfold.getHandleStats`: how many objects are held by handle (for leak checks).
pub(in crate::cdp) fn handle_stats(session: &Session) -> R {
    Ok(json!({"liveObjects": session.pw_handles.len(), "limit": MAX_LIVE_HANDLES}))
}

async fn build_env(session: &mut Session, id: u64) -> Env {
    let (vw, vh) = viewport_size(session, id);
    let url = session_url(session, id).await;
    let st = session.page_state(id);
    let media = st.emu.media_features(vw, vh);
    let has_focus = super::super::domains::page_has_focus(session, id);
    let st = session.page_state(id);
    Env {
        has_focus,
        page: id,
        viewport: (vw, vh),
        scroll: (st.scroll_x, st.scroll_y),
        media,
        url,
        device_scale_factor: if st.emu.dsf > 0.0 { st.emu.dsf } else { 1.0 },
        user_agent: st.net.user_agent.clone().unwrap_or_else(|| {
            browser_version()["userAgent"]
                .as_str()
                .unwrap_or("")
                .to_string()
        }),
    }
}

/// A held object rendered as a remote object (`Runtime.awaitPromise`: every value the runtime holds is already settled).
pub(in crate::cdp) async fn render_handle(session: &mut Session, id: u64, object_id: &str, by_value: bool) -> R {
    let value = resolve_object(session, object_id, id)?;
    render(session, id, &value, by_value, false, None)
}

/// A handle to a new empty array (`Runtime.queryObjects`: no objects of the prototype are tracked).
pub(in crate::cdp) fn empty_array_handle(session: &mut Session, id: u64) -> R {
    let value = Js::Array(Vec::new());
    let tag = object_id_for(session, id, &value, None)?;
    Ok(json!({"objects": describe(&value, &tag)}))
}

/// Registry keys (`wf-obj:N`) behind each argument, `this` first.
fn registry_keys(_params: &Value, this_id: Option<&str>, args: &[Value]) -> Vec<Option<String>> {
    let key = |o: Option<&str>| {
        o.filter(|k| k.starts_with("wf-obj:"))
            .map(ToString::to_string)
    };
    let mut out = vec![key(this_id)];
    out.extend(args.iter().map(|a| key(a["objectId"].as_str())));
    out
}

/// Store the post-call state of registry objects (`keys[i]` ↔ `states[i]`).
fn write_back(session: &mut Session, keys: &[Option<String>], states: &[Js]) {
    for (k, state) in keys.iter().zip(states.iter()) {
        if let Some(k) = k {
            if let Some(slot) = session.pw_handles.get_mut(k) {
                slot.value = state.clone();
            }
        }
    }
}

async fn apply_effects(session: &mut Session, id: u64, fx: Effects, keys: &[Option<String>]) {
    write_back(session, keys, &fx.arg_states);
    if let Some((x, y)) = fx.scroll {
        let st = session.page_state(id);
        st.scroll_x = x.max(0);
        st.scroll_y = y.max(0);
        push_env(session, id).await;
    }
    if let Some(sel) = fx.selected_all {
        session.page_state(id).selected_all = sel;
    }
}

fn failure(session: &mut Session, id: u64, f: Failure, url: &str) -> R {
    match f {
        Failure::Unsupported(m) => Err((
            -32000,
            format!("webfold cannot run this in-page function natively: {m}"),
        )),
        Failure::Thrown(name, message) => {
            let ctx = session.page_state(id).main_context.unwrap_or(0);
            let seq = {
                let st = session.page_state(id);
                st.exception_seq += 1;
                st.exception_seq
            };
            let description = if message.is_empty() {
                name.clone()
            } else {
                format!("{name}: {message}")
            };
            let mut details = exception_details(seq, &description, ctx, url);
            details["exception"]["className"] = json!(name);
            Ok(json!({"result": details["exception"].clone(), "exceptionDetails": details}))
        }
    }
}

/// Render `value` as a `Runtime.callFunctionOn` result.
fn render(
    session: &mut Session,
    page: u64,
    value: &Js,
    by_value: bool,
    playwright: bool,
    group: Option<&str>,
) -> R {
    let result = if by_value {
        if playwright {
            let mut next = 0;
            match to_wire(value, &mut next, true) {
                None => json!({"type": "undefined"}),
                Some(Value::String(s)) => json!({"type": "string", "value": s}),
                Some(Value::Bool(b)) => json!({"type": "boolean", "value": b}),
                Some(Value::Number(n)) => {
                    json!({"type": "number", "value": n, "description": n.to_string()})
                }
                Some(other) => json!({"type": "object", "value": other}),
            }
        } else {
            match value {
                Js::Undef => json!({"type": "undefined"}),
                Js::Null => json!({"type": "object", "subtype": "null", "value": Value::Null}),
                Js::Bool(b) => json!({"type": "boolean", "value": b}),
                Js::Num(_) | Js::Str(_) => describe(value, ""),
                Js::Array(_) | Js::Set(_) => {
                    json!({"type": "object", "subtype": "array", "value": to_plain(value).map_err(|m| (-32000, m))?})
                }
                other => {
                    json!({"type": "object", "value": to_plain(other).map_err(|m| (-32000, m))?})
                }
            }
        }
    } else {
        match value {
            Js::Undef | Js::Null | Js::Bool(_) | Js::Num(_) | Js::Str(_) => describe(value, ""),
            other => {
                let tag = object_id_for(session, page, other, group)?;
                describe(other, &tag)
            }
        }
    };
    Ok(json!({"result": result, "exceptionDetails": Value::Null}))
}

fn json_to_js(v: &Value) -> Js {
    match v {
        Value::Null => Js::Null,
        Value::Bool(b) => Js::Bool(*b),
        Value::Number(n) => Js::Num(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => Js::Str(s.clone()),
        Value::Array(a) => Js::Array(a.iter().map(json_to_js).collect()),
        Value::Object(o) => Js::Object(o.iter().map(|(k, x)| (k.clone(), json_to_js(x))).collect()),
    }
}

fn unserializable(s: &str) -> Js {
    match s {
        "NaN" => Js::Num(f64::NAN),
        "Infinity" => Js::Num(f64::INFINITY),
        "-Infinity" => Js::Num(f64::NEG_INFINITY),
        "-0" => Js::Num(-0.0),
        _ => Js::Undef,
    }
}

/// Playwright: `(utilityScript, ...args) => utilityScript.evaluate(isFunction, returnByValue,
/// expression, argCount, ...args, ...handles)`.
pub(in crate::cdp) async fn playwright_call(session: &mut Session, params: Value) -> R {
    let id = target_id(session)?;
    let args = params["arguments"].as_array().cloned().unwrap_or_default();
    if args.len() < 5 {
        return Err((-32602, "malformed UtilityScript.evaluate call".to_string()));
    }
    let is_function = args[1]["value"].as_bool();
    let by_value = args[2]["value"].as_bool().unwrap_or(false);
    let expression = args[3]["value"]
        .as_str()
        .ok_or((-32602, "missing expression".to_string()))?
        .to_string();
    let argc = args[4]["value"].as_u64().unwrap_or(0) as usize;

    if is_function == Some(true) {
        if let Some((html, tag)) = playwright_set_content_args(&expression, args.get(5)) {
            return serve_set_content(session, id, &html, &tag).await;
        }
    }
    // Screenshot preparation hooks: the renderer is deterministic (no animations, no caret),
    // so there is nothing to prepare or clean up. This is an explicit allowlist entry.
    if expression.contains("inPagePrepareForScreenshots")
        || expression.contains("__pwCleanupScreenshot")
    {
        return Ok(json!({"result": {"type": "undefined"}, "exceptionDetails": Value::Null}));
    }
    if is_function != Some(true) {
        if let Some(r) = evaluate_native(session, id, &expression, &json!({"returnByValue": by_value})).await {
            return r;
        }
        return evaluate_expression(session, id, &expression, by_value).await;
    }
    // `arg => globalThis[controller].deliverBindingResult(arg)`: the reply to an exposed call.
    if expression.contains("deliverBindingResult") {
        return deliver_binding(
            session,
            id,
            &args.get(5).map_or(Value::Null, |a| a["value"].clone()),
        )
        .await;
    }

    let handles: Vec<Js> = args
        .iter()
        .skip(5 + argc)
        .map(|h| match h["objectId"].as_str() {
            Some(o) => resolve_object(session, o, id),
            None => Ok(Js::Undef),
        })
        .collect::<Result<_, _>>()?;
    let jargs: Vec<Js> = args
        .iter()
        .skip(5)
        .take(argc)
        .map(|a| parse_wire(&a["value"]))
        .collect();
    let env = build_env(session, id).await;
    let url = env.url.clone();
    let (result, fx) = {
        let mut engine = session.engine.lock().await;
        run(&mut engine, env, &expression, &Js::Undef, &jargs, &handles)
    };
    let handle_keys: Vec<Option<String>> = args
        .iter()
        .skip(5 + argc)
        .map(|h| {
            h["objectId"]
                .as_str()
                .filter(|o| o.starts_with("wf-obj:"))
                .map(ToString::to_string)
        })
        .collect();
    write_back(session, &handle_keys, &fx.handle_states);
    apply_effects(session, id, fx, &[]).await;
    flush_page_events(session, id).await;
    match result {
        Ok(v) => render(
            session,
            id,
            &v,
            by_value,
            true,
            params["objectGroup"].as_str(),
        ),
        Err(f) => failure(session, id, f, &url),
    }
}

/// A field of Playwright's `serializeAsCallArgument` object (`{o: [{k, v}]}`), or of a plain JSON
/// object. The reply's `name` and `seq` arrive in the first form.
fn wire_field<'a>(arg: &'a Value, key: &str) -> Option<&'a Value> {
    match arg.get("o").and_then(Value::as_array) {
        Some(items) => items
            .iter()
            .find(|kv| kv["k"].as_str() == Some(key))
            .map(|kv| &kv["v"]),
        None => arg.get(key),
    }
}

/// Playwright's `deliverBindingResult({name, seq, result})`: settles the outstanding call `seq` of
/// the exposed function `name`, once. A call that is not outstanding throws a `TypeError`.
async fn deliver_binding(session: &mut Session, id: u64, arg: &Value) -> R {
    let name = wire_field(arg, "name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let Some(seq) = wire_field(arg, "seq").and_then(Value::as_u64) else {
        let url = session_url(session, id).await;
        return failure(
            session,
            id,
            Failure::Thrown(
                "TypeError".into(),
                "deliverBindingResult expects {name, seq}".into(),
            ),
            &url,
        );
    };
    let delivered = session
        .engine
        .lock()
        .await
        .deliver_binding_result(id, &name, seq);
    if delivered {
        return Ok(json!({"result": {"type": "undefined"}, "exceptionDetails": Value::Null}));
    }
    let url = session_url(session, id).await;
    failure(
        session,
        id,
        Failure::Thrown(
            "TypeError".into(),
            format!("no outstanding binding call {name} #{seq}"),
        ),
        &url,
    )
}

/// `Runtime.evaluate` through the interpreter. `None` means the script uses something the interpreter does not implement
/// (a timer, `fetch`, a syntax form it lacks): the caller falls back to the engine's own evaluator, which is the only path
/// that handles those few forms.
pub(in crate::cdp) async fn evaluate_native(
    session: &mut Session,
    id: u64,
    expression: &str,
    params: &Value,
) -> Option<R> {
    // Playwright's own plumbing (binding controller, screenshot hooks) is served by the engine's evaluator, which owns
    // that state; the interpreter would read `undefined` for it and throw.
    if expression.contains("__playwright") || expression.contains("__pw") {
        return None;
    }
    let by_value = params["returnByValue"].as_bool().unwrap_or(false);
    let group = params["objectGroup"].as_str().map(ToString::to_string);
    let env = build_env(session, id).await;
    let url = env.url.clone();
    let saved = session.page_state(id).eval_globals.clone();
    let (result, keep, fx) = {
        let mut engine = session.engine.lock().await;
        super::evaluate(&mut engine, env, expression, &saved)
    };
    match result {
        Err(Failure::Unsupported(m)) => {
            // WEBFOLD_NO_LIFT: report what the interpreter lacks instead of handing the script to the lifter
            if std::env::var_os("WEBFOLD_NO_LIFT").is_some() {
                session.page_state(id).eval_globals = keep;
                return Some(failure(session, id, Failure::Thrown("Unsupported".into(), m), &url));
            }
            None
        }
        Err(f) => {
            session.page_state(id).eval_globals = keep;
            flush_page_events(session, id).await;
            Some(failure(session, id, f, &url))
        }
        Ok(js) => {
            session.page_state(id).eval_globals = keep;
            apply_effects(session, id, fx, &[]).await;
            flush_page_events(session, id).await;
            Some(render(session, id, &js, by_value, false, group.as_deref()))
        }
    }
}

/// A raw expression string (`isFunction` false): the page's own engine evaluates it.
async fn evaluate_expression(
    session: &mut Session,
    id: u64,
    expression: &str,
    by_value: bool,
) -> R {
    let outcome = session
        .engine
        .lock()
        .await
        .evaluate_async(id, expression)
        .await;
    flush_page_events(session, id).await;
    match outcome {
        Ok(v) => {
            let mut r = sg_to_cdp(v);
            if !by_value {
                r["objectId"] = Value::Null;
            }
            Ok(json!({"result": r, "exceptionDetails": Value::Null}))
        }
        Err(message) => {
            let url = session_url(session, id).await;
            failure(session, id, Failure::Thrown("Error".into(), message), &url)
        }
    }
}

/// Any other `Runtime.callFunctionOn` (Puppeteer, DevTools): the function declaration is run
/// natively with `this` = the receiver object and the decoded arguments.
pub(in crate::cdp) async fn direct_call(session: &mut Session, params: Value) -> R {
    let id = target_id(session)?;
    let decl = params["functionDeclaration"]
        .as_str()
        .ok_or((-32602, "missing functionDeclaration".to_string()))?
        .to_string();
    // Puppeteer's `::-p-aria` binding installer. The binding it installs is not available, and
    // aria P-selectors fail loudly (`PuppeteerUtil.ariaQuerySelector...`), so this is a no-op.
    if decl.trim_start().starts_with("function addPageBinding(") {
        return Ok(json!({"result": {"type": "undefined"}, "exceptionDetails": Value::Null}));
    }
    let this = match params["objectId"].as_str() {
        Some(o) => resolve_object(session, o, id)?,
        None => Js::Undef,
    };
    let jargs: Vec<Js> = params["arguments"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|a| {
            if let Some(o) = a["objectId"].as_str() {
                resolve_object(session, o, id)
            } else if let Some(u) = a["unserializableValue"].as_str() {
                Ok(unserializable(u))
            } else {
                Ok(a.get("value").map_or(Js::Undef, json_to_js))
            }
        })
        .collect::<Result<_, _>>()?;
    let by_value = params["returnByValue"].as_bool().unwrap_or(false);
    let env = build_env(session, id).await;
    let url = env.url.clone();
    let (result, fx) = {
        let mut engine = session.engine.lock().await;
        run(&mut engine, env, &decl, &this, &jargs, &[])
    };
    let keys = registry_keys(
        &params,
        params["objectId"].as_str(),
        params["arguments"]
            .as_array()
            .map_or(&[][..], Vec::as_slice),
    );
    apply_effects(session, id, fx, &keys).await;
    flush_page_events(session, id).await;
    match result {
        Ok(v) => render(
            session,
            id,
            &v,
            by_value,
            false,
            params["objectGroup"].as_str(),
        ),
        Err(f) => failure(session, id, f, &url),
    }
}

/// `Runtime.getProperties` for an object returned by handle from an interpreted function:
/// array elements (as `"0"`, `"1"`, ...) and own properties, each as a remote object.
pub(in crate::cdp) fn get_properties(session: &mut Session, object_id: &str) -> R {
    let current = target_id(session)?;
    let Handle { page, value, .. } = session
        .pw_handles
        .get(object_id)
        .cloned()
        .ok_or((-32000, "Could not find object with given id".to_string()))?;
    if page != current {
        return Err(other_world());
    }
    let entries: Vec<(String, Js)> = match &value {
        Js::Array(a) | Js::Set(a) => a
            .iter()
            .enumerate()
            .map(|(i, x)| (i.to_string(), x.clone()))
            .collect(),
        Js::Object(o) => o.clone(),
        _ => Vec::new(),
    };
    let mut out: Vec<Value> = Vec::new();
    for (name, v) in entries {
        let remote = render(session, page, &v, false, false, None)?["result"].clone();
        out.push(json!({"name": name, "value": remote, "enumerable": true, "configurable": true, "writable": true, "isOwn": true}));
    }
    if let Js::Array(a) = &value {
        out.push(json!({"name": "length", "value": {"type": "number", "value": a.len(), "description": a.len().to_string()}, "enumerable": false, "isOwn": true}));
    }
    Ok(json!({"result": out, "internalProperties": [], "exceptionDetails": Value::Null}))
}

/// Everything that is due on the page before the client looks at it again: the document's scripts, then timers and
/// microtasks, then a navigation the page asked for.
pub(in crate::cdp) async fn run_deferred(session: &mut Session, id: u64) {
    run_pending_scripts(session, id).await;
    if session.engine.lock().await.world_has_work(id) {
        let env = build_env(session, id).await;
        let (fx, _more) = {
            let mut engine = session.engine.lock().await;
            super::pump(&mut engine, env)
        };
        apply_effects(session, id, fx, &[]).await;
    }
    let _ = session.engine.lock().await.drain_page_runtime(id);
    run_requested_navigation(session, id).await;
}

/// Run the scripts of a freshly loaded document in the page's world; any the interpreter cannot parse go to the
/// page's other evaluator.
pub(in crate::cdp) async fn run_pending_scripts(session: &mut Session, id: u64) {
    if !session.engine.lock().await.has_pending_scripts(id) {
        return;
    }
    let scripts = session.engine.lock().await.take_pending_scripts(id);
    let env = build_env(session, id).await;
    let (outcomes, fx) = {
        let mut engine = session.engine.lock().await;
        super::run_scripts(&mut engine, env, &scripts)
    };
    {
        let mut engine = session.engine.lock().await;
        for (src, outcome) in scripts.iter().zip(outcomes) {
            if let super::ScriptOutcome::Unparsed = outcome {
                if let Err(e) = engine.evaluate_once(id, src) {
                    engine.report_script_error(id, e);
                }
            }
        }
    }
    apply_effects(session, id, fx, &[]).await;
}

/// A page script called `location.assign`, `history.back` or the like: perform the navigation it asked for.
async fn run_requested_navigation(session: &mut Session, id: u64) {
    use crate::engine::NavRequest;
    let req = session.engine.lock().await.take_navigation_request(id);
    match req {
        Some(NavRequest::Url(url, _replace)) => {
            let _ = Box::pin(super::super::page::run_navigation(session, &url, None, None)).await;
        }
        Some(NavRequest::History(delta)) => {
            let (idx, len) = session.engine.lock().await.history_position(id);
            let target = idx as i64 + delta;
            if (0..len as i64).contains(&target) {
                let _ = Box::pin(super::super::page::page_navigate_to_history_entry(
                    session,
                    &json!({"entryId": target}),
                ))
                .await;
            }
        }
        None => {}
    }
}

/// Lend the connection's cookies and request settings to page script for the duration of one call.
pub(in crate::cdp) async fn net_begin(session: &mut Session, id: u64) {
    let ctx_name = session.context_of(id);
    let jar = session
        .contexts
        .get(&ctx_name)
        .map(|c| c.cookies.clone())
        .unwrap_or_default();
    let net = &session.page_state(id).net;
    let ctx = crate::cdp::NetCtx {
        jar,
        user_agent: net.user_agent.clone().unwrap_or_default(),
        extra_headers: net.extra_headers.clone(),
        accept_language: net.accept_language.clone(),
        offline: net.offline,
        blocked: net.blocked.clone(),
        log: Vec::new(),
        cookies_changed: false,
    };
    session.engine.lock().await.set_net_ctx(Some(ctx));
}

/// Take back what page script's requests changed: cookies, and the requests themselves as `Network.*` events.
pub(in crate::cdp) async fn net_end(session: &mut Session, id: u64) {
    let Some(ctx) = session.engine.lock().await.take_net_ctx() else { return };
    // the call may have closed the page; its state is not to be recreated
    if !session.pages.contains_key(&id) {
        return;
    }
    if ctx.cookies_changed {
        let ctx_name = session.context_of(id);
        if let Some(c) = session.contexts.get_mut(&ctx_name) {
            c.cookies = ctx.jar.clone();
        }
        cookies_to_page(session, id).await;
    }
    // `document.cookie` writes reach the jar now, so the next request carries them
    let url = session_url(session, id).await;
    if url.starts_with("http") {
        super::super::network::absorb_cookies(session, id, &url, &[]).await;
    }
    if !session.page_state(id).net.enabled {
        return;
    }
    for (n, l) in ctx.log.iter().enumerate() {
        session.page_state(id).net.request_seq += 1;
        let seq = session.page_state(id).net.request_seq;
        let request_id = format!("wfr-{id}-{seq}-{n}");
        let hdrs = |h: &[(String, String)]| {
            let mut m = serde_json::Map::new();
            for (k, v) in h {
                m.insert(k.clone(), json!(v));
            }
            Value::Object(m)
        };
        session.emit_event(
            "Network.requestWillBeSent",
            json!({
                "requestId": request_id,
                "loaderId": "",
                "documentURL": "",
                "request": {
                    "url": l.url, "method": l.method, "headers": hdrs(&l.request_headers),
                    "initialPriority": "High", "referrerPolicy": "strict-origin-when-cross-origin",
                },
                "timestamp": 0.0,
                "wallTime": 0.0,
                "initiator": {"type": "script"},
                "type": l.resource_type,
                "frameId": id.to_string(),
                "hasUserGesture": false,
            }),
        );
        if let Some(err) = &l.failed {
            session.emit_event(
                "Network.loadingFailed",
                json!({"requestId": request_id, "timestamp": 0.0, "type": l.resource_type, "errorText": err, "canceled": false}),
            );
            continue;
        }
        let mime = l
            .response_headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
            .map(|(_, v)| v.split(';').next().unwrap_or("").trim().to_string())
            .unwrap_or_default();
        session.emit_event(
            "Network.responseReceived",
            json!({
                "requestId": request_id, "loaderId": "", "timestamp": 0.0, "type": l.resource_type,
                "response": {
                    "url": l.url, "status": l.status, "statusText": "", "headers": hdrs(&l.response_headers),
                    "mimeType": mime, "connectionReused": false, "connectionId": 0,
                    "encodedDataLength": l.size, "securityState": "unknown",
                },
                "frameId": id.to_string(),
            }),
        );
        session.emit_event(
            "Network.loadingFinished",
            json!({"requestId": request_id, "timestamp": 0.0, "encodedDataLength": l.size}),
        );
    }
}

/// Show `document.cookie` the jar's cookies for the page's URL.
pub(in crate::cdp) async fn cookies_to_page(session: &mut Session, id: u64) {
    let url = session_url(session, id).await;
    let ctx = session.context_of(id);
    let visible = session
        .contexts
        .get(&ctx)
        .map(|c| c.cookies.document_visible(&url))
        .unwrap_or_default();
    session.engine.lock().await.set_page_cookies(id, visible);
}
