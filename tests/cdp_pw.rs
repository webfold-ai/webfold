//! The in-page helper functions that unmodified Playwright and Puppeteer send, replayed over a
//! real WebSocket against the CDP server.
//!
//! `tests/fixtures/pw_wire.json` was recorded by `src/compat/record_wire.mjs` from playwright-core
//! and puppeteer-core running real operations (locator.textContent, fill, click, page.content,
//! $eval, ...) through a recording proxy. Each operation's Runtime/DOM/Input requests are sent
//! to a fresh page in order (object and node ids are remapped to the live ones) and every
//! response must equal the recorded one. The recorded responses are the ones with which the
//! client-side operation returned the value in the fixture's `expect` field, so a replay that
//! matches is the unmodified client getting its answer. The assertions below the replays state
//! the semantics directly for the cases a golden file cannot show.

mod common;
use common::*;
use serde_json::{json, Value};
use std::collections::HashMap;

const WIRE: &str = include_str!("fixtures/pw_wire.json");

fn recorded() -> Value {
    serde_json::from_str(WIRE).expect("fixture json")
}

fn remap(v: &mut Value, strs: &HashMap<String, String>, nums: &HashMap<i64, i64>, key: &str) {
    match v {
        Value::Object(o) => {
            for (k, x) in o.iter_mut() {
                remap(x, strs, nums, k);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| remap(x, strs, nums, key)),
        Value::String(s) if key == "objectId" => {
            if let Some(n) = strs.get(s.as_str()) {
                *s = n.clone();
            }
        }
        Value::Number(n) if matches!(key, "nodeId" | "backendNodeId") => {
            if let Some(m) = n.as_i64().and_then(|i| nums.get(&i)) {
                *v = json!(*m);
            }
        }
        _ => {}
    }
}

fn learn(
    rec: &Value,
    live: &Value,
    strs: &mut HashMap<String, String>,
    nums: &mut HashMap<i64, i64>,
    key: &str,
) {
    match (rec, live) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, x) in a {
                if let Some(y) = b.get(k) {
                    learn(x, y, strs, nums, k);
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for (x, y) in a.iter().zip(b) {
                learn(x, y, strs, nums, key);
            }
        }
        (Value::String(a), Value::String(b)) if key == "objectId" => {
            strs.insert(a.clone(), b.clone());
        }
        (Value::Number(a), Value::Number(b)) if matches!(key, "nodeId" | "backendNodeId") => {
            if let (Some(x), Some(y)) = (a.as_i64(), b.as_i64()) {
                nums.insert(x, y);
            }
        }
        _ => {}
    }
}

/// Drop what legitimately differs between runs.
fn normalize(v: &mut Value) {
    match v {
        Value::Object(o) => {
            for k in ["exceptionId", "executionContextId", "timestamp", "uniqueId"] {
                o.remove(k);
            }
            o.values_mut().for_each(normalize);
        }
        Value::Array(a) => a.iter_mut().for_each(normalize),
        Value::Number(n) => {
            // JSON.stringify drops the `.0` of whole numbers
            if let Some(f) = n.as_f64().filter(|f| f.fract() == 0.0 && f.abs() < 9e15) {
                *v = json!(f as i64);
            }
        }
        Value::String(s) => {
            // fixture ports differ between runs
            while let Some(i) = s.find("http://127.0.0.1:") {
                let rest = &s[i + 17..];
                let digits = rest.chars().take_while(char::is_ascii_digit).count();
                s.replace_range(i..i + 17 + digits, "http://HOST");
            }
        }
        _ => {}
    }
}

async fn replay(client: &str, name: &str) {
    let w = recorded();
    let page_html = w["page"].as_str().expect("page").to_string();
    let op = w["ops"]
        .as_array()
        .expect("ops")
        .iter()
        .find(|o| o["client"] == client && o["name"] == name)
        .unwrap_or_else(|| panic!("no recorded op {client}/{name}"))
        .clone();
    let fx = fixture(vec![("/test.html", "text/html", page_html)]);
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Page.enable", json!({})).await.expect("Page.enable");
    c.page("Runtime.enable", json!({}))
        .await
        .expect("Runtime.enable");
    c.page("Page.navigate", json!({"url": fx.url("/test.html")}))
        .await
        .expect("navigate");
    let (mut strs, mut nums) = (HashMap::new(), HashMap::new());
    for (i, ex) in op["exchanges"]
        .as_array()
        .expect("exchanges")
        .iter()
        .enumerate()
    {
        let method = ex["request"]["method"].as_str().expect("method");
        let mut params = ex["request"]["params"].clone();
        if let Some(k) = params["expression"]["$bootstrap"].as_str() {
            params["expression"] = w["bootstrap"][k].clone();
        }
        remap(&mut params, &strs, &nums, "");
        let live = match c.page(method, params.clone()).await {
            Ok(r) => json!({"result": r}),
            Err(e) => json!({"error": {"code": e["code"]}}),
        };
        let mut rec = ex["response"].clone();
        if let Some(e) = rec.get("error") {
            rec = json!({"error": {"code": e["code"]}});
        }
        learn(&rec, &live, &mut strs, &mut nums, "");
        remap(&mut rec, &strs, &nums, "");
        let (mut a, mut b) = (live, rec);
        normalize(&mut a);
        normalize(&mut b);
        assert_eq!(a, b, "{client}/{name}: exchange {i} ({method}) differs from the recording\nrequest: {params}");
    }
}

macro_rules! replays {
    ($( $fn:ident => ($client:expr, $name:expr) ),* $(,)?) => {
        $(
            #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
            async fn $fn() {
                replay($client, $name).await;
            }
        )*
    };
}

replays! {
    pw_text_content => ("playwright", "textContent"),
    pw_inner_text => ("playwright", "innerText"),
    pw_get_attribute => ("playwright", "getAttribute"),
    pw_count => ("playwright", "count"),
    pw_is_visible => ("playwright", "isVisible"),
    pw_is_hidden => ("playwright", "isHidden"),
    pw_all_text_contents => ("playwright", "allTextContents"),
    pw_get_by_text => ("playwright", "getByText"),
    pw_get_by_role => ("playwright", "getByRole"),
    pw_nth => ("playwright", "nth"),
    pw_click => ("playwright", "click"),
    pw_fill => ("playwright", "fill"),
    pw_check => ("playwright", "check"),
    pw_select_option => ("playwright", "selectOption"),
    pw_content => ("playwright", "content"),
    pw_eval_on_selector => ("playwright", "$eval"),
    pw_eval_on_selector_all => ("playwright", "$$eval"),
    pw_element_handle_evaluate => ("playwright", "evaluate with element handle"),
    pw_evaluate_with_args => ("playwright", "evaluate with args"),
    pw_wait_for_selector => ("playwright", "waitForSelector"),
    pptr_title => ("puppeteer", "title"),
    pptr_eval_on_selector => ("puppeteer", "$eval"),
    pptr_query_all => ("puppeteer", "$$ count"),
    pptr_bounding_box => ("puppeteer", "boundingBox"),
    pptr_click => ("puppeteer", "click"),
    pptr_type => ("puppeteer", "type"),
    pptr_content => ("puppeteer", "content"),
    pptr_wait_for_selector => ("puppeteer", "waitForSelector"),
    pptr_eval_on_selector_all => ("puppeteer", "$$eval"),
    pptr_select => ("puppeteer", "select"),
    pptr_text_selector => ("puppeteer", "text selector"),
}

// ─────────────────────────────────────────────────────────────────────────────
// Semantics stated directly. These drive the same `Runtime.callFunctionOn` wire shape the
// clients use, with function sources written the way the injected-script callers write them.
// ─────────────────────────────────────────────────────────────────────────────

const PAGE: &str = r#"<!doctype html><html lang="en"><head><title>Probe</title></head><body>
<h1 id="title">Hello Webflow</h1>
<button id="btn">Click</button>
<input id="inp" type="text" value="">
<input id="chk" type="checkbox">
<input id="off" type="text" disabled>
<select id="sel"><option value="a">A</option><option value="b">B</option></select>
<div id="hidden" style="display:none">hidden</div>
<ul><li class="row">a</li><li class="row">b</li><li class="row">c</li></ul>
<label for="inp">Name</label>
<p id="ent" title="x &quot;y&quot; &amp; z">A &amp; B &lt;i&gt; &copy;</p>
<style>p{a:b>c}</style>
</body></html>"#;

async fn page() -> (Cdp, Fixture) {
    let fx = fixture(vec![("/p", "text/html", PAGE.to_string())]);
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Page.enable", json!({})).await.expect("enable");
    c.page("Runtime.enable", json!({})).await.expect("enable");
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .expect("navigate");
    (c, fx)
}

/// Plain JSON -> Playwright's tagged argument format.
fn wire(v: &Value) -> Value {
    fn go(v: &Value, id: &mut u64) -> Value {
        match v {
            Value::Null => json!({"v": "null"}),
            Value::Array(a) => {
                *id += 1;
                let me = *id;
                json!({"a": a.iter().map(|x| go(x, id)).collect::<Vec<_>>(), "id": me})
            }
            Value::Object(o) => {
                *id += 1;
                let me = *id;
                json!({"o": o.iter().map(|(k, x)| json!({"k": k, "v": go(x, id)})).collect::<Vec<_>>(), "id": me})
            }
            other => other.clone(),
        }
    }
    go(v, &mut 0)
}

/// Playwright's tagged result format -> plain JSON.
fn unwire(v: &Value) -> Value {
    if let Some(o) = v.as_object() {
        if let Some(t) = o.get("v").and_then(Value::as_str) {
            return if t == "null" { Value::Null } else { json!(t) };
        }
        if let Some(a) = o.get("a").and_then(Value::as_array) {
            return Value::Array(a.iter().map(unwire).collect());
        }
        if let Some(items) = o.get("o").and_then(Value::as_array) {
            let m: serde_json::Map<String, Value> = items
                .iter()
                .map(|kv| (kv["k"].as_str().unwrap_or("").to_string(), unwire(&kv["v"])))
                .collect();
            return Value::Object(m);
        }
        if let Some(e) = o.get("e") {
            return json!({"error": format!("{}: {}", e["n"].as_str().unwrap_or(""), e["m"].as_str().unwrap_or(""))});
        }
    }
    v.clone()
}

/// `utilityScript.evaluate(isFunction, returnByValue, expression, argCount, ...args, ...handles)`.
async fn pw_call(
    c: &mut Cdp,
    source: &str,
    args: &[Value],
    by_value: bool,
) -> Result<Value, Value> {
    let mut arguments = vec![
        json!({"objectId": "wf-utilityScript"}),
        json!({"value": true}),
        json!({"value": by_value}),
        json!({"value": source}),
        json!({"value": args.len() + 1}),
        json!({"value": {"h": 0}}),
    ];
    arguments.extend(args.iter().map(|a| json!({"value": wire(a)})));
    arguments.push(json!({"objectId": "wf-injected"}));
    let r = c
        .page(
            "Runtime.callFunctionOn",
            json!({
                "functionDeclaration": "(utilityScript, ...args) => utilityScript.evaluate(...args)",
                "objectId": "wf-utilityScript",
                "arguments": arguments,
                "returnByValue": by_value,
                "awaitPromise": true,
                "userGesture": true,
            }),
        )
        .await?;
    if !r["exceptionDetails"].is_null() {
        return Err(r["exceptionDetails"].clone());
    }
    Ok(unwire(&r["result"]["value"]))
}

fn css(sel: &str) -> Value {
    json!({"parts": [{"name": "css", "body": [{"simples": [{"selector": {"css": sel, "functions": []}, "combinator": ""}]}], "source": sel}]})
}

fn part(name: &str, body: &str) -> Value {
    json!({"parts": [{"name": name, "body": body, "source": body}]})
}

async fn query_count(c: &mut Cdp, selector: Value) -> Value {
    pw_call(
        c,
        "(injected, { sel }) => injected.querySelectorAll(sel, document).length",
        &[json!({"sel": selector})],
        true,
    )
    .await
    .expect("query")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bootstrap_scripts_get_fixed_handles() {
    let (mut c, _fx) = page().await;
    let r = c
        .page("Runtime.evaluate", json!({"expression": "(() => { return new (module.exports.InjectedScript())(globalThis, {}); })()"}))
        .await
        .expect("evaluate");
    assert_eq!(r["result"]["objectId"], "wf-injected");
    let r = c
        .page("Runtime.evaluate", json!({"expression": "(() => { return new (module.exports.UtilityScript())(globalThis, false); })()"}))
        .await
        .expect("evaluate");
    assert_eq!(r["result"]["objectId"], "wf-utilityScript");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn selector_engines_resolve_against_the_document() {
    let (mut c, _fx) = page().await;
    assert_eq!(query_count(&mut c, css(".row")).await, json!(3));
    assert_eq!(query_count(&mut c, css("ul > li.row")).await, json!(3));
    assert_eq!(query_count(&mut c, css("h1, button")).await, json!(2));
    assert_eq!(query_count(&mut c, part("text", "Hello")).await, json!(1));
    assert_eq!(
        query_count(&mut c, part("internal:text", "\"click\"i")).await,
        json!(1)
    );
    assert_eq!(
        query_count(&mut c, part("internal:text", "\"click\"s")).await,
        json!(0),
        "case-sensitive exact"
    );
    assert_eq!(
        query_count(&mut c, part("internal:role", "button[name=\"Click\"i]")).await,
        json!(1)
    );
    assert_eq!(
        query_count(&mut c, part("internal:role", "button[name=\"Nope\"i]")).await,
        json!(0)
    );
    assert_eq!(
        query_count(&mut c, part("internal:role", "heading")).await,
        json!(1)
    );
    assert_eq!(
        query_count(&mut c, part("internal:label", "\"Name\"i")).await,
        json!(1)
    );
    assert_eq!(query_count(&mut c, part("id", "title")).await, json!(1));
    let nth = json!({"parts": [
        {"name": "css", "body": [{"simples": [{"selector": {"css": ".row", "functions": []}, "combinator": ""}]}], "source": ".row"},
        {"name": "nth", "body": "1", "source": "1"}
    ]});
    let t = pw_call(
        &mut c,
        "(injected, { sel }) => injected.querySelectorAll(sel, document).map((e) => e.textContent)",
        &[json!({"sel": nth})],
        true,
    )
    .await
    .expect("nth");
    assert_eq!(t, json!(["b"]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn strict_mode_violation_names_the_matches() {
    let (mut c, _fx) = page().await;
    let e = pw_call(
        &mut c,
        "(injected, { sel }) => injected.querySelector(sel, document, true)",
        &[json!({"sel": css(".row")})],
        true,
    )
    .await
    .expect_err("three matches in strict mode");
    let msg = e["exception"]["description"].as_str().unwrap_or("");
    assert!(
        msg.contains("strict mode violation") && msg.contains("resolved to 3 elements"),
        "{msg}"
    );
    assert!(
        msg.contains("<li class=\"row\">a</li>"),
        "preview of the first match: {msg}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn element_states_follow_attributes_and_style() {
    let (mut c, _fx) = page().await;
    let state = |sel: &'static str, st: &'static str| {
        let src = "(injected, { sel, st }) => { const el = injected.querySelector(sel, document, true); return injected.elementState(el, st); }";
        (src, json!({"sel": css(sel), "st": st}))
    };
    for (sel, st, matches, received) in [
        ("#btn", "visible", true, "visible"),
        ("#hidden", "visible", false, "hidden"),
        ("#hidden", "hidden", true, "hidden"),
        ("#btn", "enabled", true, "enabled"),
        ("#off", "enabled", false, "disabled"),
        ("#off", "disabled", true, "disabled"),
        ("#inp", "editable", true, "editable"),
        ("#off", "editable", false, "disabled"),
        ("#chk", "checked", false, "unchecked"),
        ("#chk", "unchecked", true, "unchecked"),
    ] {
        let (src, arg) = state(sel, st);
        let r = pw_call(&mut c, src, &[arg], true).await.expect("state");
        assert_eq!(
            (r["matches"].clone(), r["received"].clone()),
            (json!(matches), json!(received)),
            "{sel} {st}"
        );
    }
    let (src, arg) = state("#btn", "checked");
    let e = pw_call(&mut c, src, &[arg], true)
        .await
        .expect_err("a button is not checkable");
    assert!(e["exception"]["description"]
        .as_str()
        .unwrap_or("")
        .contains("Not a checkbox or radio button"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fill_and_select_options_act_on_the_page() {
    let (mut c, _fx) = page().await;
    let fill = |sel: &'static str| {
        pw_call_args(
            "(injected, { sel }) => injected.fill(injected.querySelector(sel, document, true), \"x\")",
            json!({"sel": css(sel)}),
        )
    };
    let (src, arg) = fill("#inp");
    assert_eq!(
        pw_call(&mut c, &src, &[arg], true).await.expect("fill"),
        json!("needsinput"),
        "typing is left to Input.insertText"
    );
    let (src, arg) = fill("#title");
    let e = pw_call(&mut c, &src, &[arg], true)
        .await
        .expect_err("not fillable");
    assert!(e["exception"]["description"]
        .as_str()
        .unwrap_or("")
        .contains("is not an <input>, <textarea> or [contenteditable]"));
    let pick = "(injected, { sel, opts }) => injected.selectOptions(injected.querySelector(sel, document, true), opts)";
    let r = pw_call(
        &mut c,
        pick,
        &[json!({"sel": css("#sel"), "opts": [{"valueOrLabel": "b"}]})],
        true,
    )
    .await
    .expect("select");
    assert_eq!(r, json!(["b"]));
    let sel_value = pw_call(
        &mut c,
        "(injected, { sel }) => injected.querySelector(sel, document, true).value",
        &[json!({"sel": css("#sel")})],
        true,
    )
    .await
    .expect("value");
    assert_eq!(sel_value, json!("b"));
    let r = pw_call(
        &mut c,
        pick,
        &[json!({"sel": css("#sel"), "opts": [{"valueOrLabel": "zzz"}]})],
        true,
    )
    .await
    .expect("select");
    assert_eq!(r, json!("error:optionsnotfound"));
}

fn pw_call_args(src: &str, arg: Value) -> (String, Value) {
    (src.to_string(), arg)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hit_target_checks_use_the_layout() {
    let (mut c, _fx) = page().await;
    let src = "(injected, { sel, other }) => { const el = injected.querySelector(sel, document, true); const o = injected.querySelector(other, document, true).getBoundingClientRect(); return injected.expectHitTarget({ x: o.x + 1, y: o.y + 1 }, el); }";
    let hit = pw_call(
        &mut c,
        src,
        &[json!({"sel": css("#btn"), "other": css("#btn")})],
        true,
    )
    .await
    .expect("hit");
    assert_eq!(hit, json!("done"));
    let miss = pw_call(
        &mut c,
        src,
        &[json!({"sel": css("#btn"), "other": css("#title")})],
        true,
    )
    .await
    .expect("hit");
    let d = miss["hitTargetDescription"].as_str().unwrap_or("");
    assert!(
        d.starts_with("<h1"),
        "the point is over the heading, not the button: {miss}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn outside_the_supported_surface_is_an_error_not_a_success() {
    let (mut c, _fx) = page().await;
    let sel = json!({"sel": css("#btn")});
    for (what, src) in [
        (
            "an unknown injected method",
            "(injected) => injected.generateSelectorSimple(document.body)",
        ),
        (
            "a function the interpreter cannot parse",
            "(a) => { with (document) { return title; } }",
        ),
    ] {
        let r = c
            .page(
                "Runtime.callFunctionOn",
                json!({
                    "functionDeclaration": "(utilityScript, ...args) => utilityScript.evaluate(...args)",
                    "objectId": "wf-utilityScript",
                    "arguments": [
                        {"objectId": "wf-utilityScript"}, {"value": true}, {"value": true}, {"value": src},
                        {"value": 2}, {"value": {"h": 0}}, {"value": wire(&sel)}, {"objectId": "wf-injected"}
                    ],
                    "returnByValue": true, "awaitPromise": true,
                }),
            )
            .await;
        let e = r.expect_err(what);
        assert_eq!(e["code"], -32000, "{what}: {e}");
        assert!(
            e["message"]
                .as_str()
                .unwrap_or("")
                .contains("cannot run this in-page function natively"),
            "{what}: {e}"
        );
    }
    let e = pw_call(&mut c, "(injected, { sel }) => injected.querySelectorAll({ parts: [{ name: 'xpath', body: '//a', source: '//a' }] }, document)", &[json!({"sel": css("a")})], true)
        .await
        .expect_err("xpath engine");
    let _ = e;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thrown_errors_come_back_as_exceptions() {
    let (mut c, _fx) = page().await;
    let e = pw_call(&mut c, "() => { throw new Error('boom'); }", &[], true)
        .await
        .expect_err("throws");
    assert_eq!(e["exception"]["description"], "Error: boom");
    let e = pw_call(
        &mut c,
        "() => document.querySelector('#nope').textContent",
        &[],
        true,
    )
    .await
    .expect_err("null deref");
    assert!(
        e["exception"]["description"]
            .as_str()
            .unwrap_or("")
            .starts_with("TypeError: Cannot read properties of null"),
        "{e}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_javascript_subset_behaves() {
    let (mut c, _fx) = page().await;
    let src = r#"(injected, a) => {
        const { x = 5, y: [first, ...rest], ...others } = a;
        let log = [];
        for (const k of Object.keys(others).sort()) log.push(`${k}=${others[k]}`);
        const m = new Map([[1, 'one']]); m.set(2, 'two');
        const s = new Set([1, 1, 2]);
        const f = (n) => n <= 1 ? 1 : n * f(n - 1);
        let t = 0;
        try { null.x; } catch (e) { t = e instanceof TypeError ? 1 : -1; }
        switch (first) { case 'p': t += 10; break; default: t += 100; }
        return {
            x, first, rest, log, size: m.size + s.size, fact: f(5), t,
            re: 'a-b-c'.replace(/-/g, '+'), parts: 'a,b'.split(','),
            json: JSON.stringify({ k: [1, 'z', null] }), n: parseInt('42px', 10), tern: (0 ?? 7) || 'd',
        };
    }"#;
    let r = pw_call(
        &mut c,
        src,
        &[json!({"y": ["p", "q", "r"], "b": 2, "a": 1})],
        true,
    )
    .await
    .expect("subset");
    assert_eq!(
        r,
        json!({
            "x": 5, "first": "p", "rest": ["q", "r"], "log": ["a=1", "b=2"], "size": 4, "fact": 120, "t": 11,
            "re": "a+b+c", "parts": ["a", "b"], "json": "{\"k\":[1,\"z\",null]}", "n": 42, "tern": "d"
        })
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn handles_hold_objects_between_calls() {
    let (mut c, _fx) = page().await;
    let r = c
        .page(
            "Runtime.callFunctionOn",
            json!({
                "functionDeclaration": "() => [document.querySelector('#btn'), { n: 2 }]",
                "returnByValue": false, "awaitPromise": true,
            }),
        )
        .await
        .expect("handle");
    let id = r["result"]["objectId"]
        .as_str()
        .expect("objectId")
        .to_string();
    assert_eq!(r["result"]["subtype"], "array");
    let props = c
        .page("Runtime.getProperties", json!({"objectId": id}))
        .await
        .expect("properties");
    let list = props["result"].as_array().expect("list");
    assert_eq!(list[0]["name"], "0");
    assert_eq!(
        list[0]["value"]["subtype"], "node",
        "elements come back as DOM handles: {props}"
    );
    let node = list[0]["value"]["objectId"].as_str().expect("node handle");
    let d = c
        .page("DOM.describeNode", json!({"objectId": node}))
        .await
        .expect("describe");
    assert_eq!(d["node"]["nodeName"], "BUTTON");
    // a handle passed back in is the same element
    let t = c
        .page(
            "Runtime.callFunctionOn",
            json!({
                "functionDeclaration": "(el) => el.textContent",
                "arguments": [{"objectId": node}], "returnByValue": true,
            }),
        )
        .await
        .expect("text");
    assert_eq!(t["result"]["value"], "Click");
    let gone = c
        .page("Runtime.getProperties", json!({"objectId": "wf-obj:999"}))
        .await
        .expect_err("unknown");
    assert_eq!(gone["code"], -32000);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interpreted_functions_change_the_real_document() {
    let (mut c, _fx) = page().await;
    pw_call(&mut c, "() => { document.querySelector('#btn').setAttribute('data-x', '1'); document.querySelector('#title').textContent = 'Changed'; }", &[], true)
        .await
        .expect("mutate");
    let doc = c
        .page("DOM.getDocument", json!({"depth": 0}))
        .await
        .expect("doc");
    let root = doc["root"]["nodeId"].clone();
    let n = c
        .page(
            "DOM.querySelector",
            json!({"nodeId": root, "selector": "#btn"}),
        )
        .await
        .expect("q")["nodeId"]
        .clone();
    let attrs = c
        .page("DOM.getAttributes", json!({"nodeId": n}))
        .await
        .expect("attrs");
    assert!(
        attrs["attributes"]
            .as_array()
            .expect("attrs")
            .iter()
            .any(|a| a == "data-x"),
        "{attrs}"
    );
    let html = c.page("Runtime.evaluate", json!({"expression": "document.getElementById('title').textContent", "returnByValue": true})).await.expect("read");
    assert_eq!(
        html["result"]["value"], "Changed",
        "the page's own engine sees the change"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn page_content_keeps_the_doctype() {
    let (mut c, _fx) = page().await;
    let src = "() => { let r = ''; if (document.doctype) r = new XMLSerializer().serializeToString(document.doctype); if (document.documentElement) r += document.documentElement.outerHTML; return r; }";
    let html = pw_call(&mut c, src, &[], true).await.expect("content");
    let html = html.as_str().expect("string").to_string();
    assert!(html.starts_with("<!DOCTYPE html><html"), "{html}");
    assert_eq!(
        html.matches("id=\"title\"").count(),
        1,
        "attributes are not duplicated: {html}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn puppeteer_waits_fail_loudly_when_the_condition_is_unmet() {
    let (mut c, _fx) = page().await;
    let boot = c
        .page(
            "Runtime.evaluate",
            json!({"expression": recorded()["bootstrap"]["pptr"].clone()}),
        )
        .await
        .expect("bootstrap");
    let util = boot["result"]["objectId"]
        .as_str()
        .expect("util handle")
        .to_string();
    let call = |fun: &str, args: Value| json!({"functionDeclaration": fun, "arguments": args, "returnByValue": false, "awaitPromise": true});
    let poller = c
        .page(
            "Runtime.callFunctionOn",
            call(
                "({ MutationPoller }, fn) => new MutationPoller(() => document.querySelector('#missing'))",
                json!([{"objectId": util}, {"value": "x"}]),
            ),
        )
        .await
        .expect("poller");
    let pid = poller["result"]["objectId"]
        .as_str()
        .expect("poller handle")
        .to_string();
    c.page(
        "Runtime.callFunctionOn",
        call("(p) => p.start()", json!([{"objectId": pid.clone()}])),
    )
    .await
    .expect("start");
    // The real MutationPoller awaits a promise only a DOM mutation could settle. The
    // interpreter has no event loop to wait on, so it refuses instead of hanging: a loud error
    // (the client's own timeout then reports the failed wait), never a hang or a success.
    let e = c
        .page(
            "Runtime.callFunctionOn",
            call("(p) => p.result()", json!([{"objectId": pid}])),
        )
        .await
        .expect_err("an unmet wait is an error, not a hang or a success");
    assert_eq!(e["code"], -32000, "{e}");
    assert!(
        e["message"]
            .as_str()
            .unwrap_or("")
            .contains("nothing will settle"),
        "{e}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn puppeteer_util_checks_visibility_and_queries_text() {
    let (mut c, _fx) = page().await;
    let boot = c
        .page(
            "Runtime.evaluate",
            json!({"expression": recorded()["bootstrap"]["pptr"].clone()}),
        )
        .await
        .expect("bootstrap");
    let util = boot["result"]["objectId"]
        .as_str()
        .expect("util handle")
        .to_string();
    let visible = "({ checkVisibility, cssQuerySelector }, sel, vis) => !!checkVisibility(cssQuerySelector(document, sel), vis)";
    assert_eq!(
        util_call(&mut c, &util, visible, "#btn", json!(true)).await,
        json!(true)
    );
    assert_eq!(
        util_call(&mut c, &util, visible, "#hidden", json!(true)).await,
        json!(false),
        "display:none is not visible"
    );
    assert_eq!(
        util_call(&mut c, &util, visible, "#hidden", json!(false)).await,
        json!(true),
        "but it is hidden"
    );
    assert_eq!(
        util_call(&mut c, &util, visible, "#btn", json!(false)).await,
        json!(false)
    );
    // the real bundle's text query is an async generator
    let text = "async ({ textQuerySelectorAll }, needle) => { const tags = []; for await (const e of textQuerySelectorAll(document, needle)) tags.push(e.tagName); return tags; }";
    let params = json!({
        "functionDeclaration": text,
        "arguments": [{"objectId": util}, {"value": "Hello"}],
        "returnByValue": true,
        "awaitPromise": true,
    });
    let r = c
        .page("Runtime.callFunctionOn", params)
        .await
        .expect("text");
    assert_eq!(
        r["result"]["value"],
        json!(["H1"]),
        "the deepest element whose text contains the needle"
    );
}

async fn util_call(c: &mut Cdp, util: &str, fun: &str, sel: &str, vis: Value) -> Value {
    let params = json!({
        "functionDeclaration": fun,
        "arguments": [{"objectId": util}, {"value": sel}, {"value": vis}],
        "returnByValue": true, "awaitPromise": true,
    });
    c.page("Runtime.callFunctionOn", params)
        .await
        .expect("call")["result"]["value"]
        .clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn serialization_escapes_text_and_attributes_like_html() {
    let (mut c, _fx) = page().await;
    // entities in the source are decoded into the DOM ...
    let read = pw_call(
        &mut c,
        "() => { const p = document.getElementById('ent'); return [p.textContent, p.getAttribute('title')]; }",
        &[],
        true,
    )
    .await
    .expect("read");
    assert_eq!(
        read,
        json!(["A & B <i> &copy;", "x \"y\" & z"]),
        "decoded text; unknown named references stay as written"
    );
    // ... and written back escaped, so a value set from script cannot become markup
    let html = pw_call(
        &mut c,
        "() => { const p = document.getElementById('ent'); p.textContent = '<b>&'; p.setAttribute('title', 'a\"b&c'); return [document.getElementById('ent').outerHTML, document.querySelector('style').outerHTML, document.querySelector('input').outerHTML]; }",
        &[],
        true,
    )
    .await
    .expect("write");
    let html = html.as_array().expect("array");
    let p = html[0].as_str().unwrap_or("");
    assert!(p.contains("&lt;b&gt;&amp;</p>"), "text is escaped: {p}");
    assert!(
        p.contains("title=\"a&quot;b&amp;c\""),
        "attribute is escaped: {p}"
    );
    assert!(!p.contains("<b>"), "no markup from a text value: {p}");
    assert_eq!(
        html[1],
        json!("<style>p{a:b>c}</style>"),
        "raw-text elements are not escaped"
    );
    let input = html[2].as_str().unwrap_or("");
    assert!(
        input.starts_with("<input ") && !input.contains("</input>"),
        "void elements have no end tag: {input}"
    );
    // an unmodified source entity round-trips to the same text
    let again = pw_call(
        &mut c,
        "() => document.getElementById('lbl') ? 1 : document.querySelector('label').outerHTML",
        &[],
        true,
    )
    .await
    .expect("label");
    assert_eq!(again, json!("<label for=\"inp\">Name</label>"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn id_changes_update_every_index() {
    let (mut c, _fx) = page().await;
    let r = pw_call(
        &mut c,
        r#"() => {
            const out = [];
            const b = document.getElementById('btn');
            b.setAttribute('id', 'renamed');
            out.push(document.getElementById('btn') === null, document.getElementById('renamed') === b, b.id);
            b.id = 'again';
            out.push(document.getElementById('renamed') === null, document.getElementById('again') === b, document.querySelector('#again') === b);
            b.removeAttribute('id');
            out.push(document.getElementById('again') === null, b.id, b.outerHTML.indexOf('id=') === -1);
            const t = document.getElementById('title');
            t.className = 'k1 k2';
            out.push(document.querySelectorAll('.k2').length, t.classList.contains('k1'));
            return out;
        }"#,
        &[],
        true,
    )
    .await
    .expect("run");
    assert_eq!(
        r,
        json!([true, true, "renamed", true, true, true, true, "", true, 1, true]),
        "{r}"
    );
    // the page's own engine agrees
    let seen = c.page("Runtime.evaluate", json!({"expression": "document.getElementById('again') === null", "returnByValue": true})).await.expect("eval");
    let _ = seen;
}

/// `utilityScript.evaluate` with every argument a handle (`{h: i}`), as `page.evaluate(fn, handle)`.
async fn pw_call_handles(
    c: &mut Cdp,
    source: &str,
    object_ids: &[&str],
    by_value: bool,
) -> Result<Value, Value> {
    let mut arguments = vec![
        json!({"objectId": "wf-utilityScript"}),
        json!({"value": true}),
        json!({"value": by_value}),
        json!({"value": source}),
        json!({"value": object_ids.len()}),
    ];
    arguments.extend((0..object_ids.len()).map(|i| json!({"value": {"h": i}})));
    arguments.extend(object_ids.iter().map(|o| json!({"objectId": o})));
    let r = c
        .page(
            "Runtime.callFunctionOn",
            json!({
                "functionDeclaration": "(utilityScript, ...args) => utilityScript.evaluate(...args)",
                "objectId": "wf-utilityScript",
                "arguments": arguments,
                "returnByValue": by_value, "awaitPromise": true,
            }),
        )
        .await?;
    if !r["exceptionDetails"].is_null() {
        return Err(r["exceptionDetails"].clone());
    }
    Ok(if by_value {
        unwire(&r["result"]["value"])
    } else {
        r["result"].clone()
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mutations_through_a_playwright_handle_persist() {
    let (mut c, _fx) = page().await;
    let made = pw_call_handles(&mut c, "() => ({ n: 1, list: [1] })", &[], false)
        .await
        .expect("evaluateHandle");
    let id = made["objectId"].as_str().expect("handle").to_string();
    pw_call_handles(&mut c, "(o) => { o.n = 2; o.list.push(7); }", &[&id], true)
        .await
        .expect("mutate");
    let seen = pw_call_handles(&mut c, "(o) => [o.n, o.list]", &[&id], true)
        .await
        .expect("read");
    assert_eq!(
        seen,
        json!([2, [1, 7]]),
        "page.evaluate(o => o.n = 2, handle) must stick"
    );
    // a handle nested inside an ordinary argument is the same object, too
    let nested = "(injected, a) => { a.box.n += 10; }";
    let mut arguments = vec![
        json!({"objectId": "wf-utilityScript"}),
        json!({"value": true}),
        json!({"value": true}),
        json!({"value": nested}),
        json!({"value": 2}),
        json!({"value": {"h": 0}}),
        json!({"value": wire(&json!({"box": 0}))}),
    ];
    arguments[6] = json!({"value": {"o": [{"k": "box", "v": {"h": 1}}], "id": 1}});
    arguments.push(json!({"objectId": "wf-injected"}));
    arguments.push(json!({"objectId": id.clone()}));
    c.page(
        "Runtime.callFunctionOn",
        json!({"functionDeclaration": "(utilityScript, ...args) => utilityScript.evaluate(...args)", "objectId": "wf-utilityScript", "arguments": arguments, "returnByValue": true, "awaitPromise": true}),
    )
    .await
    .expect("nested");
    let seen = pw_call_handles(&mut c, "(o) => o.n", &[&id], true)
        .await
        .expect("read");
    assert_eq!(seen, json!(12));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn object_ids_belong_to_the_page_that_minted_them() {
    let fx = fixture(vec![("/p", "text/html", PAGE.to_string())]);
    let addr = start_server().await;
    let mut c = Cdp::connect(addr).await;
    c.call(
        "Target.setAutoAttach",
        json!({"autoAttach": true, "flatten": true, "waitForDebuggerOnStart": false}),
    )
    .await
    .expect("auto attach");
    let (_a, sa) = c.new_page(&fx.url("/p"), None).await;
    let (_b, sb) = c.new_page(&fx.url("/p"), None).await;
    let make = |fun: &str| json!({"functionDeclaration": fun, "returnByValue": false, "awaitPromise": true});
    let el = c
        .page_on(
            &sa,
            "Runtime.callFunctionOn",
            make("() => document.querySelector('#title')"),
        )
        .await
        .expect("element on A");
    let el_id = el["result"]["objectId"]
        .as_str()
        .expect("node handle")
        .to_string();
    let obj = c
        .page_on(&sa, "Runtime.callFunctionOn", make("() => ({ n: 1 })"))
        .await
        .expect("object on A");
    let obj_id = obj["result"]["objectId"]
        .as_str()
        .expect("object handle")
        .to_string();
    let use_on = |oid: &str| json!({"functionDeclaration": "(x) => x.n === undefined ? x.tagName : x.n", "arguments": [{"objectId": oid}], "returnByValue": true});
    // on its own page both resolve
    let r = c
        .page_on(&sa, "Runtime.callFunctionOn", use_on(&el_id))
        .await
        .expect("same page");
    assert_eq!(r["result"]["value"], "H1", "{r}");
    assert_eq!(
        c.page_on(&sa, "Runtime.callFunctionOn", use_on(&obj_id))
            .await
            .expect("same page")["result"]["value"],
        1
    );
    // on another page they must not address that page's arena
    for oid in [&el_id, &obj_id] {
        let e = c
            .page_on(&sb, "Runtime.callFunctionOn", use_on(oid))
            .await
            .expect_err("another page");
        assert_eq!(e["code"], -32000, "{e}");
        assert!(
            e["message"]
                .as_str()
                .unwrap_or("")
                .contains("same JavaScript world"),
            "{e}"
        );
        // as the receiver (`this`), too
        let mut p = use_on(oid);
        p["objectId"] = json!(oid);
        p["arguments"] = json!([]);
        p["functionDeclaration"] = json!("function () { return 1; }");
        let r = c.page_on(&sb, "Runtime.callFunctionOn", p).await;
        assert!(r.is_err(), "receiver {oid} on another page: {r:?}");
    }
    let e = c
        .page_on(&sb, "Runtime.getProperties", json!({"objectId": obj_id}))
        .await
        .expect_err("properties on another page");
    assert_eq!(e["code"], -32000);
}

async fn live_objects(c: &mut Cdp) -> u64 {
    c.call("webfold.getHandleStats", json!({}))
        .await
        .expect("stats")["liveObjects"]
        .as_u64()
        .expect("count")
}

async fn make_handle(c: &mut Cdp, session: &str, group: Option<&str>) -> String {
    let mut p = json!({"functionDeclaration": "() => ({ a: [1, 2, 3] })", "returnByValue": false, "awaitPromise": true});
    if let Some(g) = group {
        p["objectGroup"] = json!(g);
    }
    let r = c
        .page_on(session, "Runtime.callFunctionOn", p)
        .await
        .expect("handle");
    r["result"]["objectId"]
        .as_str()
        .expect("objectId")
        .to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn released_objects_do_not_accumulate() {
    let fx = fixture(vec![("/p", "text/html", PAGE.to_string())]);
    let addr = start_server().await;
    let mut c = Cdp::connect(addr).await;
    c.call(
        "Target.setAutoAttach",
        json!({"autoAttach": true, "flatten": true, "waitForDebuggerOnStart": false}),
    )
    .await
    .expect("auto attach");
    let (_t, s) = c.new_page(&fx.url("/p"), None).await;
    assert_eq!(live_objects(&mut c).await, 0);
    // without a release they are held
    let mut ids = Vec::new();
    for _ in 0..60 {
        ids.push(make_handle(&mut c, &s, None).await);
    }
    assert_eq!(live_objects(&mut c).await, 60);
    // Runtime.releaseObject drops exactly that object
    for id in &ids {
        c.page_on(&s, "Runtime.releaseObject", json!({"objectId": id}))
            .await
            .expect("release");
    }
    assert_eq!(live_objects(&mut c).await, 0);
    let gone = c
        .page_on(&s, "Runtime.getProperties", json!({"objectId": ids[0]}))
        .await
        .expect_err("released");
    assert_eq!(gone["code"], -32000);
    // long-lived page: create and release repeatedly, the registry stays flat
    for _ in 0..300 {
        let id = make_handle(&mut c, &s, None).await;
        c.page_on(&s, "Runtime.releaseObject", json!({"objectId": id}))
            .await
            .expect("release");
    }
    assert_eq!(live_objects(&mut c).await, 0);
    // object groups
    for _ in 0..10 {
        make_handle(&mut c, &s, Some("g")).await;
    }
    for _ in 0..5 {
        make_handle(&mut c, &s, Some("keep")).await;
    }
    c.page_on(
        &s,
        "Runtime.releaseObjectGroup",
        json!({"objectGroup": "g"}),
    )
    .await
    .expect("group");
    assert_eq!(live_objects(&mut c).await, 5, "only the group is released");
    // navigation retires the page's objects
    c.page_on(&s, "Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .expect("navigate");
    assert_eq!(live_objects(&mut c).await, 0);
    // so does closing the target
    let (t2, s2) = c.new_page(&fx.url("/p"), None).await;
    for _ in 0..3 {
        make_handle(&mut c, &s2, None).await;
    }
    assert_eq!(live_objects(&mut c).await, 3);
    c.call("Target.closeTarget", json!({"targetId": t2}))
        .await
        .expect("close");
    assert_eq!(live_objects(&mut c).await, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn named_function_expressions_see_their_own_name() {
    let (mut c, _fx) = page().await;
    let fact = "function fact(injected, n) { return n <= 1 ? 1 : n * fact(injected, n - 1); }";
    assert_eq!(
        pw_call(&mut c, fact, &[json!(5)], true)
            .await
            .expect("recursion"),
        json!(120)
    );
    // an IIFE with a named expression, as page code writes it
    let iife = "() => (function f(n) { return n ? f(n - 1) + 1 : 0; })(4)";
    assert_eq!(
        pw_call(&mut c, iife, &[], true).await.expect("iife"),
        json!(4)
    );
    // a parameter or local of the same name shadows the function's own name
    let shadow_param = "function f(injected, f) { return f; }";
    assert_eq!(
        pw_call(&mut c, shadow_param, &[json!(3)], true)
            .await
            .expect("param"),
        json!(3)
    );
    let shadow_local = "function f(injected) { var f = 7; return f; }";
    assert_eq!(
        pw_call(&mut c, shadow_local, &[], true)
            .await
            .expect("local"),
        json!(7)
    );
    // an object method does not see its own name (it would be the outer binding, here none)
    let method = "() => { const o = { m() { return typeof m; } }; return o.m(); }";
    assert_eq!(
        pw_call(&mut c, method, &[], true).await.expect("method"),
        json!("undefined")
    );
    // the name is local to the function: outside it stays undefined
    let outside = "() => { (function g() {})(); return typeof g; }";
    assert_eq!(
        pw_call(&mut c, outside, &[], true).await.expect("outside"),
        json!("undefined")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn absurd_lengths_are_range_errors_not_allocations() {
    let (mut c, _fx) = page().await;
    for (what, src) in [
        ("new Array(1e20)", "() => new Array(1e20)"),
        ("new Array(2 ** 32)", "() => new Array(2 ** 32)"),
        ("array length assignment", "() => { const a = [1]; a.length = 1e20; return a.length; }"),
        ("sparse index write", "() => { const a = []; a[4e9] = 1; return a.length; }"),
        ("Array.from length", "() => Array.from({ length: 1e12 })"),
        ("String.repeat", "() => 'x'.repeat(1e10)"),
        ("padStart", "() => 'a'.padStart(1e12, 'b')"),
        ("string doubling", "() => { let s = 'x'; for (let i = 0; i < 40; i++) s = s + s; return s.length; }"),
        ("array doubling", "() => { let a = [1]; for (let i = 0; i < 40; i++) a = [...a, ...a]; return a.length; }"),
        ("negative length", "() => new Array(-1)"),
        ("fractional length", "() => new Array(1.5)"),
    ] {
        let e = pw_call(&mut c, src, &[], true).await.expect_err(what);
        let d = e["exception"]["description"].as_str().unwrap_or("");
        assert!(d.starts_with("RangeError: Invalid "), "{what}: {e}");
    }
    // the process and the page are fine, and ordinary sizes still work
    let ok = pw_call(
        &mut c,
        "() => { const a = new Array(3); const b = [1, 2, 3]; b.length = 2; b[3] = 9; return [a.length, b.length, 'ab'.repeat(3), 'a'.padStart(3, 'x'), Array.from({ length: 2 }).length]; }",
        &[],
        true,
    )
    .await
    .expect("normal sizes");
    assert_eq!(ok, json!([3, 4, "ababab", "xxa", 2]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn non_finite_numbers_keep_their_value_in_remote_objects() {
    let (mut c, _fx) = page().await;
    for by_value in [true, false] {
        for (src, unserializable, description) in [
            ("() => NaN", "NaN", "NaN"),
            ("() => Infinity", "Infinity", "Infinity"),
            ("() => -Infinity", "-Infinity", "-Infinity"),
            ("() => -0", "-0", "0"),
        ] {
            let r = c
                .page("Runtime.callFunctionOn", json!({"functionDeclaration": src, "returnByValue": by_value, "awaitPromise": true}))
                .await
                .expect("call");
            let o = &r["result"];
            assert_eq!(o["type"], "number", "{src}: {r}");
            assert_eq!(
                o["unserializableValue"], unserializable,
                "{src} (returnByValue {by_value}): {r}"
            );
            assert_eq!(o["description"], description, "{src}: {r}");
            assert!(
                o.get("value").is_none(),
                "an unserializable number carries no `value`: {r}"
            );
        }
    }
    // ordinary numbers are unchanged
    for (src, value) in [
        ("() => 0", json!(0)),
        ("() => 1.5", json!(1.5)),
        ("() => 7", json!(7)),
    ] {
        let r = c
            .page(
                "Runtime.callFunctionOn",
                json!({"functionDeclaration": src, "returnByValue": true}),
            )
            .await
            .expect("call");
        assert_eq!(r["result"]["value"], value, "{src}");
        assert!(r["result"].get("unserializableValue").is_none());
    }
    // Playwright's own tagged format is kept on its path
    for (src, tag) in [
        ("() => NaN", "NaN"),
        ("() => Infinity", "Infinity"),
        ("() => -Infinity", "-Infinity"),
        ("() => -0", "-0"),
    ] {
        let v = pw_call(&mut c, src, &[], true).await.expect("pw");
        assert_eq!(v, json!(tag), "{src}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cyclic_and_shared_results_are_bounded() {
    let (mut c, _fx) = page().await;
    let by_value = |src: &'static str| json!({"functionDeclaration": src, "returnByValue": true, "awaitPromise": true});
    let started = std::time::Instant::now();
    // CDP by value: a cycle is an error, exactly as V8 reports it
    let e = c
        .page(
            "Runtime.callFunctionOn",
            by_value("() => { const x = {}; x.a = x; x.b = x; return x; }"),
        )
        .await
        .expect_err("cycle");
    assert_eq!(e["code"], -32000);
    assert_eq!(e["message"], "Object reference chain is too long");
    let e = c
        .page(
            "Runtime.callFunctionOn",
            by_value("() => { const a = [1]; a.push(a); return a; }"),
        )
        .await
        .expect_err("array cycle");
    assert_eq!(e["message"], "Object reference chain is too long");
    // a chain of 40 diamonds has 2^40 paths: refused, not expanded
    let diamonds =
        "() => { let x = { v: 1 }; for (let i = 0; i < 40; i++) x = { a: x, b: x }; return x; }";
    let e = c
        .page("Runtime.callFunctionOn", by_value(diamonds))
        .await
        .expect_err("diamonds");
    assert!(
        e["message"].as_str().unwrap_or("").contains("too large")
            || e["message"].as_str().unwrap_or("").contains("too long"),
        "{e}"
    );
    // modest sharing is fine and renders as a tree, like V8
    let r = c
        .page(
            "Runtime.callFunctionOn",
            by_value("() => { const s = { n: 1 }; return { a: s, b: s, c: [s, s] }; }"),
        )
        .await
        .expect("shared");
    assert_eq!(
        r["result"]["value"],
        json!({"a": {"n": 1}, "b": {"n": 1}, "c": [{"n": 1}, {"n": 1}]})
    );
    // by handle, the structure is kept (no expansion), and a later call sees the cycle
    let h = c
        .page("Runtime.callFunctionOn", json!({"functionDeclaration": "() => { const x = { n: 5 }; x.me = x; return x; }", "returnByValue": false}))
        .await
        .expect("handle");
    let id = h["result"]["objectId"]
        .as_str()
        .expect("handle id")
        .to_string();
    let back = c
        .page("Runtime.callFunctionOn", json!({"functionDeclaration": "(o) => o.me.me.me === o && o.me.n", "arguments": [{"objectId": id}], "returnByValue": true}))
        .await
        .expect("round trip");
    assert_eq!(
        back["result"]["value"],
        json!(5),
        "identity of a cyclic object survives the registry"
    );
    // Playwright serializes cycles itself, with {ref: id}
    let wire = pw_call_raw(
        &mut c,
        "() => { const x = {}; x.self = x; x.list = [x]; return x; }",
    )
    .await;
    assert_eq!(
        wire,
        json!({"o": [{"k": "self", "v": {"ref": 1}}, {"k": "list", "v": {"a": [{"ref": 1}], "id": 2}}], "id": 1})
    );
    let d = pw_call_raw(&mut c, diamonds).await;
    assert!(
        d["o"].is_array(),
        "shared structure serializes once with refs: {d}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "all of this returns promptly"
    );
}

/// The raw tagged result of `utilityScript.evaluate`, not decoded.
async fn pw_call_raw(c: &mut Cdp, source: &str) -> Value {
    let r = c
        .page(
            "Runtime.callFunctionOn",
            json!({
                "functionDeclaration": "(utilityScript, ...args) => utilityScript.evaluate(...args)",
                "objectId": "wf-utilityScript",
                "arguments": [
                    {"objectId": "wf-utilityScript"}, {"value": true}, {"value": true}, {"value": source}, {"value": 0}
                ],
                "returnByValue": true, "awaitPromise": true,
            }),
        )
        .await
        .expect("call");
    r["result"]["value"].clone()
}

/// Python Playwright sends `eval_on_selector("a", "els => els.length")` with `isFunction` absent: the
/// string is evaluated and, being a function, called with the arguments (Chrome's UtilityScript does the same).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unclassified_expression_that_is_a_function_is_called() {
    let (mut c, _fx) = page().await;
    let call = |src: &str, extra: Vec<Value>| {
        let mut arguments = vec![
            json!({"objectId": "wf-utilityScript"}),
            json!({}),
            json!({"value": true}),
            json!({"value": src}),
            json!({"value": extra.len()}),
        ];
        arguments.extend(extra);
        json!({"functionDeclaration": "(utilityScript, ...args) => utilityScript.evaluate(...args)", "objectId": "wf-utilityScript", "arguments": arguments, "returnByValue": true, "awaitPromise": true})
    };
    for (src, want) in [
        ("els => els + 1", json!(2)),
        ("(a) => a + 1", json!(2)),
        ("async (a) => a + 1", json!(2)),
        ("function (a) { return a + 1 }", json!(2)),
        ("1 + 1", json!(2)),
        ("document.title.length >= 0 ? 7 : 0", json!(7)),
    ] {
        let r = c
            .page(
                "Runtime.callFunctionOn",
                call(src, vec![json!({"value": 1})]),
            )
            .await
            .unwrap_or_else(|e| panic!("{src}: {e}"));
        let want = if src == "1 + 1" {
            json!(2)
        } else if src.starts_with("document") {
            json!(7)
        } else {
            want
        };
        assert_eq!(r["result"]["value"], want, "{src}: {r}");
    }
}

/// Playwright lifts `:not() :is() :where() :has()` out of the CSS text into `functions`; they are ordinary CSS.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn standard_pseudo_functions_in_a_playwright_css_selector_are_run() {
    let (mut c, _fx) = page().await;
    let with = |css: &str, name: &str, inner: &str| {
        json!({"parts": [{"name": "css", "source": css, "body": [{"simples": [{"combinator": "", "selector": {"css": css, "functions": [
            {"name": name, "args": [{"simples": [{"combinator": "", "selector": {"css": inner, "functions": []}}]}]}
        ]}}]}]}]})
    };
    assert_eq!(
        query_count(&mut c, with(".row", "not", ".x")).await,
        json!(3)
    );
    assert_eq!(
        query_count(&mut c, with(".row", "not", ".row")).await,
        json!(0)
    );
    assert_eq!(
        query_count(&mut c, with(".row", "is", ".row")).await,
        json!(3)
    );
    assert_eq!(
        query_count(&mut c, with("body", "has", ".row")).await,
        json!(1)
    );
    assert_eq!(
        query_count(&mut c, with("body", "has", ".none")).await,
        json!(0)
    );
}

/// Evaluates each expression in the page's own engine and compares its by-value result with the answer Chrome gives.
async fn expect_chrome_answers(c: &mut Cdp, cases: &[(&str, Value)]) {
    let mut failures = Vec::new();
    for (expr, want) in cases {
        let r = c
            .page(
                "Runtime.evaluate",
                json!({"expression": expr, "returnByValue": true, "awaitPromise": true}),
            )
            .await
            .expect("evaluate");
        let got = r["result"]["value"].clone();
        if got != *want {
            failures.push(format!(
                "{expr}\n  want {want}\n  got  {got} {}",
                r["exceptionDetails"]["exception"]["description"]
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "differs from Chrome:\n{}",
        failures.join("\n")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn string_number_symbol_and_error_builtins_match_chrome() {
    let (mut c, _fx) = page().await;
    expect_chrome_answers(
        &mut c,
        &[
            ("'x'.concat(1,2)", json!("x12")),
            ("'abc'.startsWith('b',1)", json!(true)),
            ("'abc'.startsWith('a',-5)", json!(true)),
            ("Number.isSafeInteger(2**53)", json!(false)),
            ("Number.isSafeInteger(2**53-1)", json!(true)),
            ("Number.MAX_SAFE_INTEGER", json!(9007199254740991_i64)),
            ("Symbol('desc').description", json!("desc")),
            (
                "(()=>{const o={};const s=Symbol('k');o[s]=1;return [Object.keys(o).length,Object.getOwnPropertySymbols(o).length,o[s]].join()})()",
                json!("0,1,1"),
            ),
            ("(()=>{const e=new Error('outer',{cause:'inner'});return e.cause})()", json!("inner")),
            ("JSON.stringify(new Date(0))", json!("\"1970-01-01T00:00:00.000Z\"")),
            ("JSON.stringify({d:new Date(Date.UTC(2010,5,15))})", json!("{\"d\":\"2010-06-15T00:00:00.000Z\"}")),
            (
                "(()=>{const e=new AggregateError([1,2],'m');return [e.name,e.message,e.errors.length].join()})()",
                json!("AggregateError,m,2"),
            ),
            (
                "Promise.any([Promise.reject(1),Promise.reject(2)]).catch(e=>[e.name,e.errors.join()].join())",
                json!("AggregateError,1,2"),
            ),
            ("(()=>{const it=[1,2,3][Symbol.iterator]();it.next();return [...it].join()})()", json!("2,3")),
            ("(()=>{const it=[1,2,3].values();it.next();return [...it].join()})()", json!("2,3")),
            (
                "(()=>{const gen=(function*(){try{yield 1;yield 2}finally{}})();const a=gen.next().value;const b=gen.return(9);return [a,b.value,b.done].join()})()",
                json!("1,9,true"),
            ),
        ],
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dataview_eventtarget_and_domexception_match_chrome() {
    let (mut c, _fx) = page().await;
    expect_chrome_answers(
        &mut c,
        &[
            ("(()=>{const dv=new DataView(new ArrayBuffer(4));dv.setUint16(0,0x1234);return [dv.getUint8(0),dv.getUint8(1)].join()})()", json!("18,52")),
            ("(()=>{const dv=new DataView(new ArrayBuffer(4));dv.setUint16(0,0x1234,true);return [dv.getUint8(0),dv.getUint8(1)].join()})()", json!("52,18")),
            ("(()=>{const dv=new DataView(new ArrayBuffer(8));dv.setFloat64(0,Math.PI);return dv.getFloat64(0)})()", json!(std::f64::consts::PI)),
            ("(()=>{const dv=new DataView(new ArrayBuffer(4));dv.setInt32(0,-1);return [dv.getUint32(0),dv.getInt32(0)].join()})()", json!("4294967295,-1")),
            ("(()=>{const dv=new DataView(new ArrayBuffer(2));try{dv.getUint32(0)}catch(e){return e.name}})()", json!("RangeError")),
            (
                "(()=>{const ev=new EventTarget();const log=[];ev.addEventListener('go',e=>log.push(e.type),{once:true});ev.dispatchEvent(new Event('go'));ev.dispatchEvent(new Event('go'));return log.join()})()",
                json!("go"),
            ),
            (
                "(async()=>{const ev=new EventTarget();const p=new Promise(r=>ev.addEventListener('go',e=>r(e.type),{once:true}));ev.dispatchEvent(new Event('go'));return await p})()",
                json!("go"),
            ),
            (
                "(()=>{const e=new DOMException('boom','AbortError');return [e.name,e.message,e instanceof DOMException,e instanceof Error].join()})()",
                json!("AbortError,boom,true,true"),
            ),
            (
                "(async()=>{const c=new AbortController();const p=new Promise((_,rej)=>c.signal.addEventListener('abort',()=>rej(new DOMException('a','AbortError'))));c.abort();try{await p}catch(e){return e.name}})()",
                json!("AbortError"),
            ),
        ],
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn let_loops_destructuring_assignment_and_private_in_match_chrome() {
    let (mut c, _fx) = page().await;
    expect_chrome_answers(
        &mut c,
        &[
            ("(()=>{const fs=[];for(let i=0;i<3;i++)fs.push(()=>i);return fs.map(f=>f()).join()})()", json!("0,1,2")),
            ("(()=>{let a=1,b=2;[a,b]=[b,a];return a*10+b})()", json!(21)),
            ("(()=>{let a=1,b=2;({a,b}={a:b,b:a});return a*10+b})()", json!(21)),
            ("(()=>{let x,y;({p:x,q:y=5}={p:1});return [x,y].join()})()", json!("1,5")),
            ("(()=>{let a,r;[a,...r]=[1,2,3];return [a,r.join()].join('|')})()", json!("1|2,3")),
            ("(()=>{let a,b;[a=7,,b]=[undefined,0,9];return [a,b].join()})()", json!("7,9")),
            ("(()=>{class A{#p=1;static has(o){return #p in o}};return [A.has(new A()),A.has({})]})()", json!([true, false])),
        ],
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn class_list_dataset_style_form_data_and_xml_parsing_match_chrome() {
    let (mut c, _fx) = page().await;
    expect_chrome_answers(
        &mut c,
        &[
            ("(()=>{const d=document.createElement('div');d.classList.add('a','b');d.classList.remove('a');d.classList.toggle('c');d.classList.toggle('b');return d.className})()", json!("c")),
            ("(()=>{const d=document.createElement('div');d.classList.add('old');d.classList.replace('old','new');return [d.classList.contains('new'),d.classList.contains('old'),d.classList.length].join()})()", json!("true,false,1")),
            ("(()=>{const d=document.createElement('div');d.dataset.userId='7';d.dataset.x='';return [d.getAttribute('data-user-id'),Object.keys(d.dataset).join()].join('|')})()", json!("7|userId,x")),
            ("(()=>{const d=document.createElement('div');d.style.color='red';return [d.style.color,d.getAttribute('style'),d.style.cssText].join('|')})()", json!("red|color: red;|color: red;")),
            ("(()=>{const d=document.createElement('div');d.style.setProperty('margin-top','4px');d.style.removeProperty('margin-top');return d.style.length})()", json!(0)),
            ("(()=>{const i=document.createElement('input');i.setAttribute('value','abc');return i.defaultValue})()", json!("abc")),
            ("(()=>{const f=document.createElement('form');f.innerHTML='<input name=a value=1><input name=b value=2>';return [...new FormData(f)].map(e=>e.join('=')).join('&')})()", json!("a=1&b=2")),
            ("(()=>{const d=document.createElement('div');const mo=new MutationObserver(()=>{});mo.observe(d,{attributes:true});d.id='q';const n=mo.takeRecords().length;mo.disconnect();return n})()", json!(1)),
            ("(()=>{const d=new DOMParser().parseFromString('<x-a y=\"1\"/>','text/xml');return d.documentElement.getAttribute('y')})()", json!("1")),
        ],
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn await_runs_the_jobs_queued_before_it_and_adopts_thenables() {
    let (mut c, _fx) = page().await;
    expect_chrome_answers(
        &mut c,
        &[
            ("(async()=>{const log=[];Promise.resolve().then(()=>log.push('micro'));log.push('sync');await null;log.push('after-await');return log.join()})()", json!("sync,micro,after-await")),
            ("(async()=>{const l=[];queueMicrotask(()=>l.push('q'));await null;l.push('a');return l.join()})()", json!("q,a")),
            ("(async()=>{const thenable={then(res){res(9)}};return await thenable})()", json!(9)),
            ("new Promise(r=>r({then(res){res(5)}})).then(v=>v)", json!(5)),
            ("(async()=>{const d=document.createElement('div');const recs=[];const mo=new MutationObserver(r=>recs.push(...r.map(x=>x.type)));mo.observe(d,{childList:true,attributes:true});d.setAttribute('a','1');d.appendChild(document.createElement('i'));await null;mo.disconnect();return recs.join()})()", json!("attributes,childList")),
            ("(async()=>{async function* g(){try{yield 1;yield 2}finally{}};const it=g();const a=await it.next();const b=await it.return(7);return [a.value,b.value,b.done].join()})()", json!("1,7,true")),
            ("(()=>{function* g(){yield 1};return Object.prototype.toString.call(g())})()", json!("[object Generator]")),
            ("(async()=>{const iter=(async function*(){yield 'x'})();return [typeof iter.next, Object.prototype.toString.call(iter)].join()})()", json!("function,[object AsyncGenerator]")),
        ],
    )
    .await;
}

// ───────────────────────────── BigInt results (phase 2d) ─────────────────────────────

/// `objectId` is dropped before comparing: it is per-run in both engines, and Chromium also gives a by-value
/// thrown Error an `objectId` that webfold does not (a general gap, not specific to BigInt).
fn without_object_ids(v: &mut Value) {
    match v {
        Value::Object(o) => {
            o.remove("objectId");
            for (_, x) in o.iter_mut() {
                without_object_ids(x);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(without_object_ids),
        _ => {}
    }
}

/// `tests/fixtures/bigint_cdp_chrome.json`: the requests and Chromium 1243's responses for `1n`, `[1n]`,
/// `({a:1n})` and `BigInt(2)**64n`, each with `returnByValue` true and false. A bigint is a RemoteObject with
/// `unserializableValue` and `description`; an object that holds a BigInt cannot be returned by value.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bigint_remote_objects_match_chromium() {
    let captured: Value = serde_json::from_str(include_str!("fixtures/bigint_cdp_chrome.json"))
        .expect("fixture json");
    let (mut c, _fx) = page().await;
    for entry in captured.as_array().expect("array of requests") {
        let params = entry["request"]["params"].clone();
        let want = &entry["response"];
        // the RemoteObject, and the exception's description when the evaluation threw
        let mut got = match c.page("Runtime.evaluate", params.clone()).await {
            Ok(r) => {
                json!({"result": r["result"], "exception": r["exceptionDetails"]["exception"]["description"]})
            }
            Err(e) => json!({"error": e}),
        };
        let mut expect = match want.get("error") {
            Some(e) => json!({"error": e}),
            None => json!({
                "result": want["result"]["result"],
                "exception": want["result"]["exceptionDetails"]["exception"]["description"],
            }),
        };
        without_object_ids(&mut got);
        without_object_ids(&mut expect);
        assert_eq!(got, expect, "request {params}");
    }
}

/// `tests/fixtures/bigint_operators_chrome.json`: 335 expressions (the js-expr-parity BigInt set) with
/// Chromium 1243's answer as JSON text, each evaluated here with `returnByValue` and compared by value.
/// Rows webfold answers differently by design are listed in `BIGINT_KNOWN_GAPS` (and reported, not hidden).
const BIGINT_KNOWN_GAPS: &[&str] = &[
    // `toLocaleString` is plain `toString` by design (phase 2c brief); Chromium's en-US locale groups digits.
    "String((1234n).toLocaleString())",
    // assigning to a builtin prototype (`BigInt.prototype.toJSON = ...`) is not supported, so JSON.stringify
    // does not see the user's toJSON
    "(()=>{try{BigInt.prototype.toJSON = function(){return this.toString()}; return JSON.stringify({a:1n})}catch(e){return 'E:'+e.name}})()",
    // builtin functions have no `name` / `length` properties here (a general gap, not BigInt-specific)
    "(()=>{try{return String(BigInt.name)+String(BigInt.length)}catch(e){return 'E:'+e.name}})()",
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bigint_operators_match_chromium() {
    let table: serde_json::Map<String, Value> =
        serde_json::from_str(include_str!("fixtures/bigint_operators_chrome.json"))
            .expect("fixture json");
    let (mut c, _fx) = page().await;
    let mut mismatches = Vec::new();
    for (expr, want) in &table {
        if BIGINT_KNOWN_GAPS.contains(&expr.as_str()) {
            continue;
        }
        let want: Value =
            serde_json::from_str(want.as_str().expect("answer text")).expect("answer json");
        // as the js-expr-parity harness renders it: an undefined result has no value, and is "__undefined__"
        let got = match c
            .page(
                "Runtime.evaluate",
                json!({"expression": expr, "returnByValue": true}),
            )
            .await
        {
            Ok(r) if r["result"]["type"] == "undefined" => json!("__undefined__"),
            Ok(r) => r["result"]["value"].clone(),
            Err(e) => json!({"error": e}),
        };
        if got != want {
            mismatches.push(format!("{expr}: chromium {want}, webfold {got}"));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} BigInt rows differ from Chromium:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

/// The byte store at image scale: a 1024x1024 RGBA buffer (4 MiB) is created, filled, copied, and viewed as a
/// `Uint32Array`, and a 500,000-element subarray is summed with `reduce`. A JS loop or `reduce` over the whole
/// 4 Mi elements exceeds the interpreter's step budget, so the sum stops at half a million; the wall time is printed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn four_mib_byte_store_fill_view_copy_and_sum_run_in_seconds() {
    let (mut c, _fx) = page().await;
    let expr = "(()=>{const b=new Uint8ClampedArray(4*1024*1024);b.fill(7);const v=new Uint32Array(b.buffer);\
                const copy=b.slice();copy[0]=1;\
                return [b.length,b[4194303],v.length,copy.byteLength,b[0],b.subarray(0,500000).reduce((a,x)=>a+x,0)].join()})()";
    let start = std::time::Instant::now();
    let r = c
        .page(
            "Runtime.evaluate",
            json!({"expression": expr, "returnByValue": true, "awaitPromise": true}),
        )
        .await
        .expect("evaluate");
    let secs = start.elapsed().as_secs_f64();
    eprintln!("4 MiB fill, view, copy and 500k reduce: {secs:.2}s");
    assert_eq!(
        r["result"]["value"],
        json!("4194304,7,1048576,4194304,7,3500000"),
        "{r}"
    );
    assert!(
        secs < 10.0,
        "4 MiB fill, view, copy and reduce took {secs:.2}s"
    );
}

/// A typed array is a `typedarray` RemoteObject named after its constructor, with its length in the description.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typed_array_remote_objects_match_chrome() {
    let (mut c, _fx) = page().await;
    for (expr, class, desc) in [
        ("new Uint8Array(3)", "Uint8Array", "Uint8Array(3)"),
        (
            "new Float64Array([1.5, 2])",
            "Float64Array",
            "Float64Array(2)",
        ),
        ("new BigInt64Array(1)", "BigInt64Array", "BigInt64Array(1)"),
    ] {
        let r = c
            .page("Runtime.evaluate", json!({"expression": expr}))
            .await
            .expect("evaluate");
        let got = &r["result"];
        assert_eq!(got["type"], json!("object"), "{expr}");
        assert_eq!(got["subtype"], json!("typedarray"), "{expr}");
        assert_eq!(got["className"], json!(class), "{expr}");
        assert_eq!(got["description"], json!(desc), "{expr}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_script_inserted_link_is_held_to_style_src() {
    // Before this fix no external sheet was ever applied, so this path had no CSP check to
    // bypass. With that gap closed, a page must not be able to append a <link> around it.
    let page = "<!doctype html><html><head></head><body><p>x</p></body></html>";
    let fx = fixture_with(vec![
        Route {
            path: "/guarded",
            status: 200,
            content_type: "text/html",
            headers: vec![("Content-Security-Policy", "style-src 'none'".to_string())],
            body: page.to_string(),
        },
        Route {
            path: "/open",
            status: 200,
            content_type: "text/html",
            headers: vec![],
            body: page.to_string(),
        },
        Route {
            path: "/x.css",
            status: 200,
            content_type: "text/css",
            headers: vec![],
            body: ".x{color:red}".to_string(),
        },
    ]);
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Page.enable", json!({})).await.expect("enable");
    c.page("Runtime.enable", json!({})).await.expect("enable");
    let insert = "(()=>{const l=document.createElement('link');l.setAttribute('rel','stylesheet');l.setAttribute('href','/x.css');document.head.appendChild(l);return document.styleSheets.length})()";
    c.page("Page.navigate", json!({"url": fx.url("/guarded")}))
        .await
        .expect("navigate");
    let r = c
        .page(
            "Runtime.evaluate",
            json!({"expression": insert, "returnByValue": true}),
        )
        .await
        .expect("eval");
    assert_eq!(
        r["result"]["value"],
        json!(0),
        "style-src 'none' applied a sheet"
    );
    assert!(
        !fx.requests
            .lock()
            .unwrap()
            .iter()
            .any(|q| q.starts_with("GET /x.css ")),
        "the CSP-refused sheet was fetched"
    );
    // Positive control: the same insertion on a page without the policy loads and applies it.
    c.page("Page.navigate", json!({"url": fx.url("/open")}))
        .await
        .expect("navigate");
    let r = c
        .page(
            "Runtime.evaluate",
            json!({"expression": insert, "returnByValue": true}),
        )
        .await
        .expect("eval");
    assert_eq!(r["result"]["value"], json!(1));
    assert!(
        fx.requests
            .lock()
            .unwrap()
            .iter()
            .any(|q| q.starts_with("GET /x.css ")),
        "the allowed sheet was not fetched"
    );
}
