//! The CDP side of the injected-script interpreter: decoding `Runtime.callFunctionOn`
//! arguments, the remote-object handle registry, and encoding results.

use super::{
    describe, parse_wire, run, to_plain, to_wire, Arg, Effects, Env, Failure, Js, RunOpts,
};
use crate::cdp::session::PendingAwait;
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
    } else if expr.contains("sourceURL=pptr:internal")
        && expr.contains("module.exports.default")
        && std::env::var_os("WEBFOLD_PPTR_STUB").is_some()
    {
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
fn resolve_object(session: &Session, object_id: &str, page: u64) -> Result<Arg, (i64, String)> {
    let gone = || (-32000, "Could not find object with given id".to_string());
    // a frame's bootstrap objects carry `@<page>`
    let object_id = object_id.split('@').next().unwrap_or(object_id);
    match object_id {
        UTILITY_ID => Ok(Arg::Js(Js::Utility)),
        INJECTED_ID => Ok(Arg::Js(Js::Injected)),
        PUPPETEER_ID => Ok(Arg::Js(Js::PuppeteerUtil)),
        WINDOW_ID => Ok(Arg::Js(Js::Window)),
        other => {
            if let Some(n) = other
                .strip_prefix("node:")
                .and_then(|n| n.parse::<u64>().ok())
            {
                return match session.nodes.resolve(n) {
                    Some((owner, _)) if owner != page => Err(other_world()),
                    Some((_, NodeRef::Element(i))) => Ok(Arg::Js(Js::Element(i))),
                    Some((_, NodeRef::Document)) => Ok(Arg::Js(Js::Document)),
                    Some((_, NodeRef::Text(t))) => Ok(Arg::Js(Js::Text(t))),
                    _ => Err(gone()),
                };
            }
            match handle_page(other) {
                Some(owner) if owner != page => Err(other_world()),
                Some(_) => Ok(Arg::Handle(other.to_string())),
                None => Err(gone()),
            }
        }
    }
}

/// The page that minted a held-object id (`wf-obj:<page>:<n>`).
fn handle_page(id: &str) -> Option<u64> {
    id.strip_prefix("wf-obj:")?.split(':').next()?.parse().ok()
}

/// Most live objects a page may hold by handle before the client must release some.
const MAX_LIVE_HANDLES: usize = 50_000;

/// The object id a remote object carries: nodes and the fixed stand-ins are named by the session, anything else was
/// kept by id when the call returned.
fn object_id_for(
    session: &mut Session,
    page: u64,
    j: &Js,
    handle: Option<&str>,
) -> Result<String, (i64, String)> {
    Ok(match j {
        Js::Element(i) => format!("node:{}", session.nodes.id_for(page, NodeRef::Element(*i))),
        Js::Document => format!("node:{}", session.nodes.id_for(page, NodeRef::Document)),
        Js::Text(t) => format!("node:{}", session.nodes.id_for(page, NodeRef::Text(*t))),
        Js::Window => WINDOW_ID.to_string(),
        Js::Injected => INJECTED_ID.to_string(),
        Js::PuppeteerUtil => PUPPETEER_ID.to_string(),
        Js::Utility => UTILITY_ID.to_string(),
        _ => handle.map(ToString::to_string).unwrap_or_default(),
    })
}

fn collect_elements(j: &Js, out: &mut Vec<usize>) {
    match j {
        Js::Element(i) => out.push(*i),
        Js::Array(a) | Js::Set(a) => a.iter().for_each(|x| collect_elements(x, out)),
        Js::Object(o) => o.iter().for_each(|(_, x)| collect_elements(x, out)),
        Js::Map(m) => m.iter().for_each(|(k, v)| {
            collect_elements(k, out);
            collect_elements(v, out);
        }),
        _ => {}
    }
}

/// CDP `DeepSerializedValue` (the WebDriver BiDi value format) of a result: what chromedriver asks for with
/// `serializationOptions: {serialization: "deep"}`.
fn deep_value(j: &Js, nodes: &std::collections::HashMap<usize, Value>, depth: usize) -> Value {
    if depth > 500 {
        return json!({"type": "object"});
    }
    match j {
        Js::Undef => json!({"type": "undefined"}),
        Js::Null => json!({"type": "null"}),
        Js::Bool(b) => json!({"type": "boolean", "value": b}),
        Js::Num(n) => {
            if n.is_nan() {
                json!({"type": "number", "value": "NaN"})
            } else if n.is_infinite() {
                json!({"type": "number", "value": if *n > 0.0 { "Infinity" } else { "-Infinity" }})
            } else if *n == 0.0 && n.is_sign_negative() {
                json!({"type": "number", "value": "-0"})
            } else {
                json!({"type": "number", "value": n})
            }
        }
        Js::Str(s) => json!({"type": "string", "value": s}),
        Js::Array(a) => {
            json!({"type": "array", "value": a.iter().map(|x| deep_value(x, nodes, depth + 1)).collect::<Vec<_>>()})
        }
        Js::Set(a) => {
            json!({"type": "set", "value": a.iter().map(|x| deep_value(x, nodes, depth + 1)).collect::<Vec<_>>()})
        }
        Js::Map(m) => {
            json!({"type": "map", "value": m.iter().map(|(k, v)| json!([deep_value(k, nodes, depth + 1), deep_value(v, nodes, depth + 1)])).collect::<Vec<_>>()})
        }
        Js::Object(o) => {
            json!({"type": "object", "value": o.iter().map(|(k, v)| json!([k, deep_value(v, nodes, depth + 1)])).collect::<Vec<_>>()})
        }
        Js::Element(i) => nodes
            .get(i)
            .cloned()
            .unwrap_or_else(|| json!({"type": "node"})),
        Js::Document => json!({"type": "node", "value": {"nodeType": 9, "childNodeCount": 1}}),
        Js::Text(_) => json!({"type": "node", "value": {"nodeType": 3}}),
        Js::Window => json!({"type": "window", "value": {"context": "", "isTopLevel": true}}),
        Js::Error { .. } => json!({"type": "error"}),
        Js::Func => json!({"type": "function"}),
        _ => json!({"type": "object"}),
    }
}

/// Add `deepSerializedValue` to a rendered result when the call asked for deep serialization.
async fn add_deep(session: &mut Session, page: u64, params: &Value, value: &Js, rendered: &mut R) {
    if params["serializationOptions"]["serialization"].as_str() != Some("deep") {
        return;
    }
    let Ok(res) = rendered else { return };
    let mut els = Vec::new();
    collect_elements(value, &mut els);
    let mut nodes = std::collections::HashMap::new();
    let loader = session.loader_id(page);
    for i in els {
        let oid = object_id_for(session, page, &Js::Element(i), None).unwrap_or_default();
        let backend: i64 = oid.trim_start_matches("node:").parse().unwrap_or(0);
        let info = {
            let engine = session.engine.lock().await;
            engine.with_document(page, |d| {
                d.elements.get(i).map(|e| {
                    let attrs: serde_json::Map<String, Value> = e.attrs().map(|(k, v)| (k.to_string(), json!(v))).collect();
                    json!({
                        "backendNodeId": backend,
                        "loaderId": loader,
                        "nodeType": 1,
                        "nodeValue": "",
                        "localName": e.tag_name.to_ascii_lowercase(),
                        "namespaceURI": e.namespace_uri.clone().unwrap_or_else(|| "http://www.w3.org/1999/xhtml".into()),
                        "childNodeCount": e.node.children.len(),
                        "attributes": attrs,
                        "shadowRoot": Value::Null,
                    })
                })
            })
        };
        if let Some(Some(info)) = info {
            nodes.insert(i, json!({"type": "node", "value": info, "objectId": oid}));
        }
    }
    res["result"]["deepSerializedValue"] = deep_value(value, &nodes, 0);
}

/// `Runtime.releaseObject`: drop one handle. Ids that name page nodes or fixed helpers are
/// accepted and ignored (their lifetime is the page's).
pub(in crate::cdp) async fn release_object(session: &mut Session, params: &Value) -> R {
    let id = params["objectId"]
        .as_str()
        .ok_or((-32602, "missing objectId".to_string()))?;
    if let Some(page) = handle_page(id) {
        session.engine.lock().await.release_handle(page, id);
    }
    Ok(json!({}))
}

/// `Runtime.releaseObjectGroup`: drop every handle created with that `objectGroup`.
pub(in crate::cdp) async fn release_object_group(session: &mut Session, params: &Value) -> R {
    let group = params["objectGroup"]
        .as_str()
        .ok_or((-32602, "missing objectGroup".to_string()))?;
    session.engine.lock().await.release_handle_group(group);
    Ok(json!({}))
}

/// `webfold.getHandleStats`: how many objects are held by handle (for leak checks).
pub(in crate::cdp) async fn handle_stats(session: &Session) -> R {
    let engine = session.engine.lock().await;
    let live: usize = engine
        .page_ids()
        .into_iter()
        .map(|p| engine.handle_count(p))
        .sum();
    Ok(json!({"liveObjects": live, "limit": MAX_LIVE_HANDLES}))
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

/// `Runtime.awaitPromise`: the held object, settled and rendered.
pub(in crate::cdp) async fn render_handle(
    session: &mut Session,
    id: u64,
    object_id: &str,
    by_value: bool,
) -> R {
    let held = resolve_object(session, object_id, id)?;
    let Arg::Handle(hid) = held else {
        // a node or a fixed stand-in is not a promise: it is its own value
        let Arg::Js(j) = held else {
            return Err((-32000, "Could not find object with given id".to_string()));
        };
        return render(session, id, &j, by_value, false, None);
    };
    let env = build_env(session, id).await;
    let url = env.url.clone();
    let out = {
        let mut engine = session.engine.lock().await;
        super::await_held(
            &mut engine,
            env,
            &hid,
            &RunOpts {
                want_handle: !by_value,
                group: None,
                suspend: false,
                replay: false,
                await_promise: true,
            },
        )
    };
    apply_effects(session, id, out.effects).await;
    flush_page_events(session, id).await;
    match out.result {
        Ok(v) => render(session, id, &v, by_value, false, out.handle.as_deref()),
        Err(f) => failure(session, id, f, &url),
    }
}

/// A handle to a new empty array (`Runtime.queryObjects`: no objects of the prototype are tracked).
pub(in crate::cdp) async fn empty_array_handle(session: &mut Session, id: u64) -> R {
    let env = build_env(session, id).await;
    let (value, tag) = {
        let mut engine = session.engine.lock().await;
        super::new_array_handle(&mut engine, env, None)
    };
    Ok(json!({"objects": describe(&value, &tag)}))
}

async fn apply_effects(session: &mut Session, id: u64, fx: Effects) {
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
        Failure::Gone => Err((-32000, "Could not find object with given id".to_string())),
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
    handle: Option<&str>,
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
                Js::Num(_) | Js::BigInt(_) | Js::Str(_) => describe(value, ""),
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
            Js::Undef | Js::Null | Js::Bool(_) | Js::Num(_) | Js::BigInt(_) | Js::Str(_) => {
                describe(value, "")
            }
            other => {
                let tag = object_id_for(session, page, other, handle)?;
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
        // a BigInt argument is its decimal text with the `n`
        s if s.ends_with('n') => super::bigint::BigInt::parse_js_literal(&s[..s.len() - 1])
            .map_or(Js::Undef, |b| Js::BigInt(b.to_string())),
        _ => Js::Undef,
    }
}

/// Playwright: `(utilityScript, ...args) => utilityScript.evaluate(isFunction, returnByValue,
/// expression, argCount, ...args, ...handles)`.
/// Whether `src` is a function expression (`function ...`, `async function ...`, `x => ...`,
/// `(a, b) => ...`, `async (a) => ...`), not a call or a value.
fn looks_like_function(src: &str) -> bool {
    let t = src.trim_start();
    let t = t.strip_prefix("async").map_or(t, |r| {
        if r.starts_with(|c: char| c.is_whitespace() || c == '(') {
            r.trim_start()
        } else {
            t
        }
    });
    if t.starts_with("function")
        && !t[8..].starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '$')
    {
        return true;
    }
    let Some(i) = t.find("=>") else { return false };
    let head = t[..i].trim_end();
    let ident = !head.is_empty()
        && head
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$');
    let params = head.starts_with('(') && head.ends_with(')') && head.matches('(').count() == 1;
    ident || params
}

pub(in crate::cdp) async fn playwright_call(session: &mut Session, params: Value) -> R {
    let id = target_id(session)?;
    let args = params["arguments"].as_array().cloned().unwrap_or_default();
    if args.len() < 5 {
        return Err((-32602, "malformed UtilityScript.evaluate call".to_string()));
    }
    // `isFunction` is absent when the client sends a string it cannot classify (Python's
    // `eval_on_selector("a", "els => ...")`): the expression is evaluated and, if it is a function,
    // called with the arguments (UtilityScript.evaluate). A function expression is told by its syntax.
    let is_function = args[1]["value"].as_bool().or_else(|| {
        let src = args[3]["value"].as_str()?;
        looks_like_function(src).then_some(true)
    });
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
        if let Some(r) = evaluate_native(
            session,
            id,
            &expression,
            &json!({"returnByValue": by_value, "awaitPromise": params["awaitPromise"].clone()}),
        )
        .await
        {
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

    let handles: Vec<Arg> = args
        .iter()
        .skip(5 + argc)
        .map(|h| match h["objectId"].as_str() {
            Some(o) => resolve_object(session, o, id),
            None => Ok(Arg::Js(Js::Undef)),
        })
        .collect::<Result<_, _>>()?;
    let jargs: Vec<Arg> = args
        .iter()
        .skip(5)
        .take(argc)
        .map(|a| Arg::Js(parse_wire(&a["value"])))
        .collect();
    let env = build_env(session, id).await;
    let url = env.url.clone();
    let group = params["objectGroup"].as_str().map(ToString::to_string);
    let replay = session.replaying;
    let out = {
        let mut engine = session.engine.lock().await;
        run(
            &mut engine,
            env,
            &expression,
            &Arg::Js(Js::Undef),
            &jargs,
            &handles,
            &RunOpts {
                want_handle: !by_value,
                group: group.as_deref(),
                suspend: true,
                replay,
                await_promise: params["awaitPromise"].as_bool().unwrap_or(false),
            },
        )
    };
    apply_effects(session, id, out.effects).await;
    flush_page_events(session, id).await;
    if let (Some(h), Some(true)) = (out.pending.clone(), params["awaitPromise"].as_bool()) {
        return park_await(session, id, h, by_value);
    }
    if let Some(r) = park_dialog(session, id, &out.result) {
        return r;
    }
    match out.result {
        Ok(v) => render(session, id, &v, by_value, true, out.handle.as_deref()),
        Err(f) => failure(session, id, f, &url),
    }
}

/// The call stopped at a `confirm`/`prompt` nobody has answered: its reply waits, and the command runs again with the
/// answer once the client gives it.
fn park_dialog(session: &mut Session, page: u64, result: &Result<Js, Failure>) -> Option<R> {
    if !matches!(result, Err(Failure::Unsupported(m)) if m == "\u{1}dialog-suspend") {
        return None;
    }
    let replay = session.current_call.clone();
    session.defer_await = Some(PendingAwait {
        page,
        object_id: String::new(),
        by_value: false,
        reply: None,
        replay,
    });
    Some(Ok(json!({})))
}

/// The reply waits for the promise: the connection loop sends it once the client has let the page settle.
fn park_await(session: &mut Session, page: u64, object_id: String, by_value: bool) -> R {
    session.defer_await = Some(PendingAwait {
        page,
        object_id,
        by_value,
        reply: None,
        replay: None,
    });
    Ok(json!({}))
}

/// Replies that were parked on pending promises and can go out now. Runs what is due on each page first.
pub(in crate::cdp) async fn poll_awaits(session: &mut Session) -> Vec<Value> {
    let mut ready = Vec::new();
    let parked = std::mem::take(&mut session.awaits);
    for p in parked {
        if let Some((method, params)) = p.replay.clone() {
            // a call that stopped at a dialog runs again once the dialog has been answered
            if session.page_state(p.page).open_dialog.is_some() {
                session.awaits.push(p);
                continue;
            }
            session.target_id = Some(p.page.to_string());
            session.replaying = true;
            let r = crate::cdp::dispatch::dispatch(session, &method, params).await;
            session.replaying = false;
            let (id, sid) = p.reply.clone().unwrap_or((Value::Null, None));
            if let Some(mut again) = session.defer_await.take() {
                again.reply = Some((id, sid));
                session.awaits.push(again);
                continue;
            }
            let mut resp = match r {
                Ok(v) => json!({"id": id, "result": v}),
                Err((code, msg)) => json!({"id": id, "error": {"code": code, "message": msg}}),
            };
            if let Some(s) = sid {
                resp["sessionId"] = json!(s);
            }
            ready.push(resp);
            continue;
        }
        run_deferred(session, p.page).await;
        let env = build_env(session, p.page).await;
        let still = {
            let mut engine = session.engine.lock().await;
            super::handle_pending(&mut engine, env, &p.object_id)
        };
        let paused = session.engine.lock().await.has_paused_requests(p.page);
        if still && paused {
            session.awaits.push(p);
            continue;
        }
        session.target_id = Some(p.page.to_string());
        let r = render_handle(session, p.page, &p.object_id, p.by_value).await;
        let (id, sid) = p.reply.clone().unwrap_or((Value::Null, None));
        let mut resp = match r {
            Ok(v) => json!({"id": id, "result": v}),
            Err((code, msg)) => json!({"id": id, "error": {"code": code, "message": msg}}),
        };
        if let Some(s) = sid {
            resp["sessionId"] = json!(s);
        }
        ready.push(resp);
    }
    ready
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
    let replay = session.replaying;
    let env = build_env(session, id).await;
    let url = env.url.clone();
    let out = {
        let mut engine = session.engine.lock().await;
        super::evaluate(
            &mut engine,
            env,
            expression,
            &RunOpts {
                want_handle: !by_value,
                group: group.as_deref(),
                suspend: true,
                replay,
                await_promise: params["awaitPromise"].as_bool().unwrap_or(false),
            },
        )
    };
    if let (Some(h), Some(true)) = (out.pending.clone(), params["awaitPromise"].as_bool()) {
        // announce the held request before the reply is parked, or the client never learns of it
        flush_page_events(session, id).await;
        return Some(park_await(session, id, h, by_value));
    }
    if matches!(&out.result, Err(Failure::Unsupported(m)) if m == "\u{1}dialog-suspend") {
        flush_page_events(session, id).await;
        return park_dialog(session, id, &out.result);
    }
    match out.result {
        Err(Failure::Unsupported(m)) => {
            // WEBFOLD_NO_LIFT: report what the interpreter lacks instead of handing the script to the lifter
            // and a BigInt literal never reaches the lifter, whose integers cannot hold one
            let bigint = params["expression"]
                .as_str()
                .is_some_and(super::lex::has_bigint_literal);
            if std::env::var_os("WEBFOLD_NO_LIFT").is_some() || bigint {
                return Some(failure(
                    session,
                    id,
                    Failure::Thrown("Unsupported".into(), m),
                    &url,
                ));
            }
            None
        }
        Err(f) => {
            flush_page_events(session, id).await;
            Some(failure(session, id, f, &url))
        }
        Ok(js) => {
            apply_effects(session, id, out.effects).await;
            flush_page_events(session, id).await;
            Some(render(
                session,
                id,
                &js,
                by_value,
                false,
                out.handle.as_deref(),
            ))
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
        None => Arg::Js(Js::Undef),
    };
    let jargs: Vec<Arg> = params["arguments"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|a| {
            if let Some(o) = a["objectId"].as_str() {
                resolve_object(session, o, id)
            } else if let Some(u) = a["unserializableValue"].as_str() {
                Ok(Arg::Js(unserializable(u)))
            } else {
                Ok(Arg::Js(a.get("value").map_or(Js::Undef, json_to_js)))
            }
        })
        .collect::<Result<_, _>>()?;
    let by_value = params["returnByValue"].as_bool().unwrap_or(false);
    let env = build_env(session, id).await;
    let url = env.url.clone();
    let group = params["objectGroup"].as_str().map(ToString::to_string);
    let replay = session.replaying;
    let out = {
        let mut engine = session.engine.lock().await;
        run(
            &mut engine,
            env,
            &decl,
            &this,
            &jargs,
            &[],
            &RunOpts {
                want_handle: !by_value,
                group: group.as_deref(),
                suspend: true,
                replay,
                await_promise: params["awaitPromise"].as_bool().unwrap_or(false),
            },
        )
    };
    apply_effects(session, id, out.effects).await;
    flush_page_events(session, id).await;
    if let (Some(h), Some(true)) = (out.pending.clone(), params["awaitPromise"].as_bool()) {
        return park_await(session, id, h, by_value);
    }
    if let Some(r) = park_dialog(session, id, &out.result) {
        return r;
    }
    match out.result {
        Ok(v) => {
            let mut r = render(session, id, &v, by_value, false, out.handle.as_deref());
            add_deep(session, id, &params, &v, &mut r).await;
            r
        }
        Err(f) => failure(session, id, f, &url),
    }
}

/// `Runtime.getProperties` for a held object: array elements (as `"0"`, `"1"`, ...), own properties and `length`,
/// each as a remote object.
/// `DOMDebugger.getEventListeners` for an element, the document or the window.
pub(in crate::cdp) async fn event_listeners(session: &mut Session, object_id: &str) -> R {
    let id = target_id(session)?;
    let held = resolve_object(session, object_id, id)?;
    let backend = match &held {
        Arg::Js(Js::Element(i)) => Some(session.nodes.id_for(id, NodeRef::Element(*i))),
        _ => None,
    };
    let env = build_env(session, id).await;
    let found = {
        let mut engine = session.engine.lock().await;
        super::listeners_of(&mut engine, env, &held, None)
    };
    let url = session_url(session, id).await;
    let found = match found {
        Ok(f) => f,
        Err(f) => return failure(session, id, f, &url),
    };
    let listeners: Vec<Value> = found
        .into_iter()
        .map(|l| {
            let mut o = json!({
                "type": l.ty, "useCapture": l.capture, "passive": false, "once": l.once,
                "scriptId": "0", "lineNumber": 0, "columnNumber": 0,
                "handler": {"type": "function", "className": "Function", "description": "function", "objectId": l.handler},
            });
            if let Some(b) = backend {
                o["backendNodeId"] = json!(b);
            }
            o
        })
        .collect();
    Ok(json!({"listeners": listeners}))
}

pub(in crate::cdp) async fn get_properties(
    session: &mut Session,
    object_id: &str,
    accessors_only: bool,
) -> R {
    let current = target_id(session)?;
    match handle_page(object_id) {
        Some(p) if p != current => return Err(other_world()),
        None => return Err((-32000, "Could not find object with given id".to_string())),
        _ => {}
    }
    let env = build_env(session, current).await;
    let props = {
        let mut engine = session.engine.lock().await;
        super::properties(&mut engine, env, object_id, None)
    };
    let url = session_url(session, current).await;
    let props = match props {
        Ok(p) => p,
        Err(f) => return failure(session, current, f, &url),
    };
    let mut out: Vec<Value> = Vec::new();
    for p in props {
        if let Some((get, set)) = &p.accessor {
            let func = |h: &Option<String>| match h {
                Some(id) => {
                    json!({"type": "function", "className": "Function", "description": "function", "objectId": id})
                }
                None => json!({"type": "undefined"}),
            };
            out.push(json!({"name": p.name, "get": func(get), "set": func(set), "enumerable": p.enumerable, "configurable": true, "isOwn": true}));
            continue;
        }
        if accessors_only {
            continue;
        }
        let remote = render(
            session,
            current,
            &p.value,
            false,
            false,
            p.handle.as_deref(),
        )?["result"]
            .clone();
        out.push(json!({"name": p.name, "value": remote, "enumerable": p.enumerable, "configurable": true, "writable": true, "isOwn": true}));
    }
    Ok(json!({"result": out, "internalProperties": [], "exceptionDetails": Value::Null}))
}

/// Everything that is due on the page before the client looks at it again: the document's scripts, then timers and
/// microtasks, then a navigation the page asked for.
pub(in crate::cdp) async fn run_deferred(session: &mut Session, id: u64) {
    run_due_work(session, id).await;
    run_pending_navigation(session, id).await;
    process_frames(session, id).await;
}

/// What is due on the page before a command's response: its scripts, timers and microtasks. A navigation a script asked
/// for is not part of it: `run_pending_navigation` performs that once the response is out.
pub(in crate::cdp) async fn run_due_work(session: &mut Session, id: u64) {
    run_pending_scripts(session, id).await;
    if session.engine.lock().await.world_has_work(id) {
        let env = build_env(session, id).await;
        let (fx, _more) = {
            let mut engine = session.engine.lock().await;
            super::pump(&mut engine, env)
        };
        apply_effects(session, id, fx).await;
    }
    let _ = session.engine.lock().await.drain_page_runtime(id);
}

/// The documents of the page's `<iframe>`s: load the new ones, run what is due in them, send the `postMessage` calls that
/// are waiting. Repeats while that keeps producing work (a frame loading can add frames and messages).
pub(in crate::cdp) async fn process_frames(session: &mut Session, id: u64) {
    use crate::engine::NavRequest;
    for _ in 0..8 {
        let mut progressed = false;
        let (reqs, subtree, gone) = {
            let mut engine = session.engine.lock().await;
            let subtree = engine.frame_subtree(id);
            for p in &subtree {
                engine.sync_frames(*p);
            }
            let after = engine.frame_subtree(id);
            let gone: Vec<u64> = subtree.into_iter().filter(|p| !after.contains(p)).collect();
            (engine.take_frame_requests(), after, gone)
        };
        for child in gone {
            super::super::frames::announce_detached(session, child);
        }
        for (child, parent, el) in reqs {
            progressed = true;
            load_frame(session, child, parent, el).await;
        }
        for child in subtree.into_iter().skip(1) {
            let (worked, nav) = {
                let mut engine = session.engine.lock().await;
                (
                    super::pump_frame(&mut engine, child),
                    engine.take_navigation_request(child),
                )
            };
            progressed |= worked;
            if let Some(NavRequest::Url(url, _)) = nav {
                progressed = true;
                let parent_url = session
                    .engine
                    .lock()
                    .await
                    .page_url(child)
                    .unwrap_or("")
                    .to_string();
                let url = super::super::input::resolve_url(&parent_url, &url);
                let _ = Box::pin(super::super::page::load_document(
                    session, child, &url, None, None,
                ))
                .await;
            }
        }
        progressed |= super::deliver_frame_messages(&mut *session.engine.lock().await);
        if !progressed {
            break;
        }
    }
}

/// Load the document of iframe element `el` of `parent` into its child page and tell the iframe.
async fn load_frame(session: &mut Session, child: u64, parent: u64, el: usize) {
    let (src, srcdoc, parent_url) = {
        let engine = session.engine.lock().await;
        let attrs = engine
            .with_document(parent, |d| {
                d.elements.get(el).map(|e| {
                    (
                        e.attr("src").map(str::to_string),
                        e.attr("srcdoc").map(str::to_string),
                    )
                })
            })
            .flatten()
            .unwrap_or((None, None));
        (
            attrs.0,
            attrs.1,
            engine.page_url(parent).unwrap_or("").to_string(),
        )
    };
    if let Some(html) = srcdoc {
        {
            let mut engine = session.engine.lock().await;
            let _ = engine
                .commit_document(child, "about:srcdoc", &html, 200, Vec::new())
                .await;
            engine.inherit_origin(child, parent);
        }
        run_pending_scripts(session, child).await;
    } else if let Some(s) = src.filter(|s| !s.trim().is_empty() && s.trim() != "about:blank") {
        let url = super::super::input::resolve_url(&parent_url, s.trim());
        let _ = Box::pin(super::super::page::load_document(
            session, child, &url, None, None,
        ))
        .await;
    }
    super::super::frames::announce_frame(session, child).await;
    let mut engine = session.engine.lock().await;
    super::dispatch_frame_load(&mut engine, parent, el);
}

/// Run the scripts of a freshly loaded document in the page's world; any the interpreter cannot parse go to the
/// page's other evaluator.
pub(in crate::cdp) async fn run_pending_scripts(session: &mut Session, id: u64) {
    let held = session.engine.lock().await.take_held_scripts(id);
    if !held.is_empty() {
        let env = build_env(session, id).await;
        super::hold_scripts(&mut *session.engine.lock().await, env, &held);
    }
    if !session.engine.lock().await.has_pending_scripts(id) {
        // a document without scripts is complete once it is installed
        let mut engine = session.engine.lock().await;
        if engine.page_loading(id) {
            engine.set_loading(id, false);
        }
        return;
    }
    let (scripts, elems, kinds) = {
        let mut engine = session.engine.lock().await;
        let scripts = engine.take_pending_scripts(id);
        let elems = engine.take_pending_script_elems(id);
        (scripts, elems, engine.take_pending_script_kinds(id))
    };
    let mut tags: Vec<u32> = Vec::new();
    if session.enabled_domains.has(&"Debugger".to_string()) {
        let url = session_url(session, id).await;
        for s in &scripts {
            let sid = super::super::debugger::script_seen(
                session,
                id,
                s,
                Some(&url),
                super::script_parses(s),
            );
            tags.push(sid as u32);
        }
        super::super::debugger::sync_breakpoints(session, id, 0).await;
    }
    let env = build_env(session, id).await;
    let (outcomes, fx) = {
        let mut engine = session.engine.lock().await;
        super::run_scripts(&mut engine, env, &scripts, &tags, &elems, &kinds)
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
    apply_effects(session, id, fx).await;
}

/// Perform the navigation a page script asked for, if one is pending (a submitted form, a `javascript:` link). The CDP
/// server calls this once a command's response is out, so the client has the response before the document changes.
pub(in crate::cdp) async fn run_pending_navigation(session: &mut Session, id: u64) {
    // a `javascript:` link can queue a form submission, which is one more step (bounded: a page that loops forever is
    // stopped here, as a browser stops a navigation loop)
    for _ in 0..4 {
        if !session.engine.lock().await.has_navigation_request(id) {
            break;
        }
        run_requested_navigation(session, id).await;
    }
}

/// A `javascript:` URL a page navigated to (a link's `href`, `location.href`): its code runs in the page, as a script
/// does. The document is not replaced by the value the code returns.
pub(in crate::cdp) async fn run_javascript_url(session: &mut Session, id: u64, url: &str) {
    let code = url.strip_prefix("javascript:").unwrap_or(url).to_string();
    let env = build_env(session, id).await;
    let (_outcomes, fx) = {
        let mut engine = session.engine.lock().await;
        super::run_scripts(&mut engine, env, &[code], &[0], &[None], &[])
    };
    apply_effects(session, id, fx).await;
}

/// A page script called `location.assign`, `history.back` or the like: perform the navigation it asked for.
async fn run_requested_navigation(session: &mut Session, id: u64) {
    use crate::engine::NavRequest;
    if session.engine.lock().await.has_navigation_request(id) {
        super::super::lifecycle::emit_notes(session, id).await;
    }
    let req = session.engine.lock().await.take_navigation_request(id);
    match req {
        Some(NavRequest::Url(url, _replace)) if url.starts_with("javascript:") => {
            run_javascript_url(session, id, &url).await
        }
        Some(NavRequest::Url(url, _replace)) => {
            let _ = Box::pin(super::super::page::run_navigation(
                session, &url, None, None,
            ))
            .await;
        }
        Some(NavRequest::Download(url, name)) => {
            let base = session_url(session, id).await;
            let honoured = crate::cdp::input::download_attr_honoured(&base, &url);
            let _ = Box::pin(super::super::page::run_navigation(
                session,
                &url,
                None,
                Some(crate::engine::DownloadAttr { honoured, name }),
            ))
            .await;
        }
        Some(NavRequest::Submit(form, submitter)) => {
            let _ = Box::pin(crate::cdp::input::send_form(session, id, form, submitter)).await;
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
    net_slot_acquire(session).await;
    let ctx_name = session.context_of(id);
    let jar = session
        .contexts
        .get(&ctx_name)
        .map(|c| c.cookies.clone())
        .unwrap_or_default();
    let cache = session
        .contexts
        .get(&ctx_name)
        .map(|c| c.subresource_cache.clone());
    let cache_disabled = session.page_state(id).cache_disabled;
    let net = &session.page_state(id).net;
    let ctx = crate::cdp::NetCtx {
        cache,
        cache_disabled,
        jar,
        user_agent: net.user_agent.clone().unwrap_or_default(),
        extra_headers: net.extra_headers.clone(),
        accept_language: net.accept_language.clone(),
        offline: net.offline,
        blocked: net.blocked.clone(),
        log: Vec::new(),
        cookies_changed: false,
        handle_auth: net.fetch_enabled && net.fetch_handle_auth,
        intercept: if net.fetch_enabled {
            Some(
                net.fetch_patterns
                    .iter()
                    .map(|p| (p.url.clone(), p.resource_type.clone(), p.response_stage))
                    .collect(),
            )
        } else {
            None
        },
    };
    session.engine.lock().await.set_net_ctx(Some(ctx));
}

/// The engine holds one network context, lent by whichever connection is running a command. Two connections whose commands
/// overlap would swap each other's out from under a page request, which then failed as offline. A command takes the slot
/// for the length of its lend; one that holds it for long (a paused debugger, a long wait) is not waited on for more than a
/// moment, and its neighbour runs as it did before the slot existed.
async fn net_slot_acquire(session: &mut Session) {
    static SLOT: std::sync::OnceLock<std::sync::Arc<tokio::sync::Mutex<()>>> =
        std::sync::OnceLock::new();
    if session.net_slot.is_some() {
        return;
    }
    let slot = SLOT
        .get_or_init(|| std::sync::Arc::new(tokio::sync::Mutex::new(())))
        .clone();
    if let Ok(guard) =
        tokio::time::timeout(std::time::Duration::from_millis(1_500), slot.lock_owned()).await
    {
        session.net_slot = Some(guard);
    }
}

/// Take back what page script's requests changed: cookies, and the requests themselves as `Network.*` events.
pub(in crate::cdp) async fn net_end(session: &mut Session, id: u64) {
    let _slot = session.net_slot.take();
    let Some(ctx) = session.engine.lock().await.take_net_ctx() else {
        return;
    };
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
    // failed and error-status requests are console-like `Log` entries whether or not `Network` is enabled
    for l in &ctx.log {
        if let Some(err) = &l.failed {
            super::super::domains::log_entry(
                session,
                id,
                2,
                "error",
                &format!("Failed to load resource: {err}"),
                &l.url,
            );
        } else if l.status >= 400 {
            super::super::domains::log_entry(
                session,
                id,
                2,
                "error",
                &format!(
                    "Failed to load resource: the server responded with a status of {} ()",
                    l.status
                ),
                &l.url,
            );
        }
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
                    "hasPostData": l.post.is_some(), "postData": l.post,
                },
                "timestamp": 0.0,
                "wallTime": 0.0,
                "initiator": {"type": "script"},
                "type": l.resource_type,
                "frameId": id.to_string(),
                "hasUserGesture": false,
            }),
        );
        if let Some(p) = &l.post {
            session
                .page_state(id)
                .net
                .post_bodies
                .insert(request_id.clone(), p.clone());
        }
        session.emit_event(
            "Network.requestWillBeSentExtraInfo",
            json!({"requestId": request_id, "associatedCookies": [], "headers": hdrs(&l.request_headers), "connectTiming": {"requestTime": 0.0}}),
        );
        if l.from_cache {
            session.emit_event(
                "Network.requestServedFromCache",
                json!({"requestId": request_id}),
            );
        }
        if let Some(err) = &l.failed {
            session.emit_event(
                "Network.loadingFailed",
                json!({"requestId": request_id, "timestamp": 0.0, "type": l.resource_type, "errorText": err, "canceled": false}),
            );
            continue;
        }
        session.emit_event(
            "Network.responseReceivedExtraInfo",
            json!({"requestId": request_id, "blockedCookies": [], "headers": hdrs(&l.response_headers), "statusCode": l.status, "resourceIPAddressSpace": "Local"}),
        );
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
                    "encodedDataLength": l.size, "securityState": "unknown", "fromDiskCache": l.from_cache,
                },
                "frameId": id.to_string(),
            }),
        );
        session.emit_event(
            "Network.dataReceived",
            json!({"requestId": request_id, "timestamp": 0.0, "dataLength": l.size, "encodedDataLength": l.size}),
        );
        session.emit_event(
            "Network.loadingFinished",
            json!({"requestId": request_id, "timestamp": 0.0, "encodedDataLength": l.size}),
        );
        let entry = match std::str::from_utf8(&l.body) {
            Ok(t) => (t.to_string(), false),
            Err(_) => (super::globals::base64_encode(&l.body), true),
        };
        session.page_state(id).net.bodies.insert(request_id, entry);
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

/// A change to the `Debugger` domain's state for page `id`.
pub(in crate::cdp) async fn debug_control(session: &mut Session, id: u64, op: &str, flag: bool) {
    let env = build_env(session, id).await;
    let mut engine = session.engine.lock().await;
    super::debug_control(&mut engine, env, op, flag);
}

/// A `ServiceWorker`-domain event for registration `idx` (see `pw::sw_event`).
pub(in crate::cdp) async fn sw_event(
    session: &mut Session,
    id: u64,
    idx: usize,
    kind: &str,
    fields: Vec<(&str, Js)>,
) -> Result<(), String> {
    let env = build_env(session, id).await;
    let r = {
        let mut engine = session.engine.lock().await;
        super::sw_event(&mut engine, env, idx, kind, fields)
    };
    flush_page_events(session, id).await;
    r
}

/// Hand the interpreter the breakpoints that apply to page `id`'s scripts, and the tag the next evaluation is positioned with.
pub(in crate::cdp) async fn debug_sync(
    session: &mut Session,
    id: u64,
    breakpoints: Vec<(String, u32, u32)>,
    off: bool,
    tag: u32,
) {
    let env = build_env(session, id).await;
    let mut engine = session.engine.lock().await;
    super::debug_sync(&mut engine, env, breakpoints, off, tag);
}

/// `Profiler.start` (`true`) / `Profiler.stop` (`false`) on page `id`.
pub(in crate::cdp) async fn profile_control(
    session: &mut Session,
    id: u64,
    start: bool,
) -> Option<Value> {
    let env = build_env(session, id).await;
    let mut engine = session.engine.lock().await;
    super::profile_control(&mut engine, env, start)
}

/// The body of the response a request is held at (response stage).
pub(in crate::cdp) async fn paused_response_body(
    session: &mut Session,
    id: u64,
    token: u64,
) -> Option<Vec<u8>> {
    let env = build_env(session, id).await;
    let mut engine = session.engine.lock().await;
    super::paused_body(&mut engine, env, token)
}

/// The client answered `Fetch.requestPaused` for a request page script made: let that request run, answer or fail.
pub(in crate::cdp) async fn settle_paused_request(
    session: &mut Session,
    id: u64,
    token: u64,
    decision: super::PausedDecision,
) -> bool {
    net_begin(session, id).await;
    let env = build_env(session, id).await;
    let found = {
        let mut engine = session.engine.lock().await;
        super::settle_paused(&mut engine, env, token, decision)
    };
    net_end(session, id).await;
    super::super::lifecycle::flush_page_events(session, id).await;
    found
}
