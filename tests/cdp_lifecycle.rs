//! Item 2: page lifecycle, init scripts, dialogs, bindings, console and exception events, over a
//! real WebSocket against the in-process CDP server and a loopback HTTP fixture.
//!
//! Negative mutation controls live in `tools/webfold/cdp_controls.py` (each names the test that
//! must turn RED).

mod common;
use common::*;
use serde_json::{json, Value};

fn page_html(body: &str) -> String {
    format!("<!doctype html><html><head><title>T</title></head><body>{body}</body></html>")
}

async fn enabled_page(addr: std::net::SocketAddr) -> Cdp {
    let mut c = Cdp::with_page(addr).await;
    c.page("Page.enable", json!({})).await.unwrap();
    c.page("Runtime.enable", json!({})).await.unwrap();
    c.page("Page.setLifecycleEventsEnabled", json!({"enabled": true}))
        .await
        .unwrap();
    c.clear_events();
    c
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn navigation_emits_chrome_ordered_lifecycle_with_one_loader_id() {
    let fx = fixture(vec![
        ("/a", "text/html", page_html("<p id=a>a</p>")),
        ("/b", "text/html", page_html("<p id=b>b</p>")),
    ]);
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;

    let r = c
        .page("Page.navigate", json!({"url": fx.url("/a")}))
        .await
        .unwrap();
    let loader = r["loaderId"].as_str().unwrap().to_string();
    assert!(r["errorText"].is_null());

    let names = c.event_names();
    let pos = |n: &str| {
        names
            .iter()
            .position(|x| x == n)
            .unwrap_or_else(|| panic!("missing {n} in {names:?}"))
    };
    let order = [
        "Page.frameStartedLoading",
        "lifecycle:init",
        "Page.frameNavigated",
        "Runtime.executionContextCreated",
        "Page.domContentEventFired",
        "lifecycle:DOMContentLoaded",
        "Page.loadEventFired",
        "lifecycle:load",
        // Chrome stops loading the frame at load and reports networkIdle only after the
        // network has been quiet, so networkIdle comes last (src/cdp/lifecycle.rs).
        "Page.frameStoppedLoading",
        "lifecycle:networkIdle",
    ];
    let positions: Vec<usize> = order.iter().map(|n| pos(n)).collect();
    assert!(
        positions.windows(2).all(|w| w[0] < w[1]),
        "wrong order {names:?}"
    );

    // every lifecycle event and the committed frame carry the loader id Page.navigate returned
    for e in c.events_named("Page.lifecycleEvent") {
        assert_eq!(e["params"]["loaderId"], loader.as_str());
    }
    assert_eq!(
        c.events_named("Page.frameNavigated")[0]["params"]["frame"]["loaderId"],
        loader.as_str()
    );
    // timestamps are monotonic, not the constants 0.1/0.2/0.3 the old server hard-coded
    let ts: Vec<f64> = c
        .events_named("Page.lifecycleEvent")
        .iter()
        .map(|e| e["params"]["timestamp"].as_f64().unwrap())
        .collect();
    assert!(ts.windows(2).all(|w| w[0] <= w[1]));
    assert!(
        ts.iter().any(|t| *t > 0.31) || ts.windows(2).any(|w| w[0] != w[1]),
        "constant timestamps: {ts:?}"
    );

    // a second navigation is a different loader
    c.clear_events();
    let r2 = c
        .page("Page.navigate", json!({"url": fx.url("/b")}))
        .await
        .unwrap();
    assert_ne!(r2["loaderId"].as_str().unwrap(), loader);
    for e in c.events_named("Page.lifecycleEvent") {
        assert_eq!(e["params"]["loaderId"], r2["loaderId"]);
    }
    assert_eq!(
        c.eval_value("document.getElementById('b').textContent")
            .await,
        "b"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lifecycle_events_only_when_enabled_but_load_events_always() {
    let fx = fixture(vec![("/a", "text/html", page_html("<p>a</p>"))]);
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Page.enable", json!({})).await.unwrap();
    c.clear_events();
    c.page("Page.navigate", json!({"url": fx.url("/a")}))
        .await
        .unwrap();
    assert!(
        c.events_named("Page.lifecycleEvent").is_empty(),
        "{:?}",
        c.event_names()
    );
    assert_eq!(c.events_named("Page.loadEventFired").len(), 1);
    assert_eq!(c.events_named("Page.domContentEventFired").len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fragment_navigation_is_same_document() {
    let fx = fixture(vec![("/a", "text/html", page_html("<p id=a>a</p>"))]);
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": fx.url("/a")}))
        .await
        .unwrap();
    c.clear_events();
    let r = c
        .page(
            "Page.navigate",
            json!({"url": format!("{}#section", fx.url("/a"))}),
        )
        .await
        .unwrap();
    assert!(
        r.get("loaderId").is_none(),
        "same-document navigation has no new loader: {r}"
    );
    let names = c.event_names();
    assert!(
        names.contains(&"Page.navigatedWithinDocument".to_string()),
        "{names:?}"
    );
    assert!(
        !names.contains(&"Page.frameNavigated".to_string()),
        "{names:?}"
    );
    assert!(
        !names.iter().any(|n| n.starts_with("lifecycle:")),
        "{names:?}"
    );
    let h = c
        .page("Page.getNavigationHistory", json!({}))
        .await
        .unwrap();
    assert!(h["entries"].as_array().unwrap().last().unwrap()["url"]
        .as_str()
        .unwrap()
        .ends_with("#section"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_navigation_is_a_result_with_error_text() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    // port 1 on loopback: nothing listens
    let r = c
        .page("Page.navigate", json!({"url": "http://127.0.0.1:1/x"}))
        .await
        .unwrap();
    assert_eq!(r["errorText"], "net::ERR_CONNECTION_REFUSED", "{r}");
    let names = c.event_names();
    assert!(
        !names.contains(&"Page.frameNavigated".to_string()),
        "{names:?}"
    );
    assert!(
        names.contains(&"Page.frameStoppedLoading".to_string()),
        "{names:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn init_scripts_run_before_page_scripts_on_every_navigation_and_can_be_removed() {
    let page = "<!doctype html><html><body><p id=o>x</p><script>console.log(\"page-script\")</script></body></html>".to_string();
    let fx = fixture(vec![("/p", "text/html", page)]);
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    let id = c
        .page(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({"source": "console.log(\"init-script\")"}),
        )
        .await
        .unwrap()["identifier"]
        .as_str()
        .unwrap()
        .to_string();

    let console_lines = |c: &Cdp| -> Vec<String> {
        c.events_named("Runtime.consoleAPICalled")
            .iter()
            .map(|e| {
                e["params"]["args"][0]["value"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect()
    };
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    assert_eq!(console_lines(&c), ["init-script", "page-script"]);

    // second navigation: runs again, still first
    c.clear_events();
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    assert_eq!(console_lines(&c), ["init-script", "page-script"]);

    // about:blank documents get it too
    c.clear_events();
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    assert_eq!(console_lines(&c), ["init-script"]);

    // removed: gone on the next navigation
    c.page(
        "Page.removeScriptToEvaluateOnNewDocument",
        json!({"identifier": id}),
    )
    .await
    .unwrap();
    c.clear_events();
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    assert_eq!(console_lines(&c), ["page-script"]);
    let err = c
        .page(
            "Page.removeScriptToEvaluateOnNewDocument",
            json!({"identifier": "999"}),
        )
        .await
        .unwrap_err();
    assert_eq!(err["code"], -32602);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn console_calls_and_uncaught_script_errors_become_runtime_events() {
    let page = "<!doctype html><html><body><script>this is ( not javascript</script></body></html>"
        .to_string();
    let fx = fixture(vec![("/bad", "text/html", page)]);
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": fx.url("/bad")}))
        .await
        .unwrap();
    let thrown = c.events_named("Runtime.exceptionThrown");
    assert_eq!(thrown.len(), 1, "{:?}", c.event_names());
    let d = &thrown[0]["params"]["exceptionDetails"];
    assert_eq!(d["text"], "Uncaught");
    assert!(d["exception"]["description"].as_str().unwrap().len() > 3);

    c.clear_events();
    let r = c.eval("console.log(\"hello-console\")").await;
    assert!(r["exceptionDetails"].is_null());
    let logs = c.events_named("Runtime.consoleAPICalled");
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0]["params"]["args"][0]["value"], "hello-console");
    assert_eq!(logs[0]["params"]["type"], "log");
    // the same line is announced once, not again on the next evaluate
    c.clear_events();
    c.eval("1+1").await;
    assert!(c.events_named("Runtime.consoleAPICalled").is_empty());

    // a syntax error in Runtime.evaluate is exceptionDetails, not a protocol error
    let r = c.eval("this is ( not javascript").await;
    assert_eq!(r["exceptionDetails"]["text"], "Uncaught", "{r}");
    assert_eq!(r["result"]["subtype"], "error");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bindings_report_calls_made_by_page_code() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    // before registration nothing is reported
    c.clear_events();
    c.eval("window.wfPing(\"early\")").await;
    assert!(c.events_named("Runtime.bindingCalled").is_empty());
    c.page("Runtime.addBinding", json!({"name": "wfPing"}))
        .await
        .unwrap();
    c.clear_events();
    c.eval("window.wfPing(\"payload-1\")").await;
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls.len(), 1, "{:?}", c.event_names());
    assert_eq!(calls[0]["params"]["name"], "wfPing");
    assert_eq!(calls[0]["params"]["payload"], "payload-1");
    assert!(calls[0]["params"]["executionContextId"].as_u64().unwrap() > 0);
    c.page("Runtime.removeBinding", json!({"name": "wfPing"}))
        .await
        .unwrap();
    c.clear_events();
    c.eval("window.wfPing(\"late\")").await;
    assert!(c.events_named("Runtime.bindingCalled").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binding_is_a_function_and_exposed_calls_reach_the_client_in_wire_format() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    // Playwright registers its transport binding first, then exposes each function through
    // its binding controller (what `page.exposeFunction` evaluates in every frame).
    c.page(
        "Runtime.addBinding",
        json!({"name": "__playwright__binding__"}),
    )
    .await
    .unwrap();
    assert_eq!(
        c.eval_value("typeof window.__playwright__binding__").await,
        "function"
    );
    assert_eq!(c.eval_value("typeof window.wfAdd").await, "undefined");
    // Playwright evaluates the registration as an IIFE (see its `initScript`).
    let r = c
        .eval("(() => {\n  globalThis['__playwright__binding__controller__'].addBinding(\"wfAdd\")\n})();")
        .await;
    assert!(r["exceptionDetails"].is_null(), "{r}");
    assert_eq!(c.eval_value("typeof window.wfAdd").await, "function");
    c.clear_events();
    c.eval(r#"window.wfAdd("x", "y")"#).await;
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls.len(), 1, "{:?}", c.event_names());
    assert_eq!(calls[0]["params"]["name"], "__playwright__binding__");
    let wire: Value =
        serde_json::from_str(calls[0]["params"]["payload"].as_str().unwrap()).unwrap();
    assert_eq!(
        wire,
        json!({"name": "wfAdd", "seq": 1, "serializedArgs": ["x", "y"]})
    );
    // Playwright's cleanup script drops the function again.
    c.eval(r#"{ globalThis['__playwright__binding__controller__'].removeBinding("wfAdd") };"#)
        .await;
    assert_eq!(c.eval_value("typeof window.wfAdd").await, "undefined");
    c.clear_events();
    c.eval(r#"window.wfAdd("late")"#).await;
    assert!(c.events_named("Runtime.bindingCalled").is_empty());
    // Without the transport function, exposing is accepted and the call throws a TypeError: the
    // exposed function exists (`typeof` is "function") and reports nothing to the client.
    c.eval(r#"{ globalThis['__playwright__binding__controller__'].removeBinding("__playwright__binding__") };"#)
        .await;
    let r = c
        .eval(r#"globalThis['__playwright__binding__controller__'].addBinding("wfOther")"#)
        .await;
    assert!(r["exceptionDetails"].is_null(), "{r}");
    assert_eq!(c.eval_value("typeof window.wfOther").await, "function");
    c.clear_events();
    let r = c.eval(r#"window.wfOther("x")"#).await;
    assert!(!r["exceptionDetails"].is_null(), "{r}");
    assert!(c.events_named("Runtime.bindingCalled").is_empty());
    // The carrier itself cannot be exposed: every exposed call would call itself.
    let r = c
        .eval(r#"globalThis['__playwright__binding__controller__'].addBinding("__playwright__binding__")"#)
        .await;
    assert!(!r["exceptionDetails"].is_null(), "{r}");
}

/// Install Playwright's transport function and expose `name` through the controller, as
/// `page.exposeFunction` does (`addBinding(name, false)` in Playwright 1.5x).
async fn expose(c: &mut Cdp, name: &str, two_args: bool) {
    c.eval(&format!(
        "(() => {{\n  globalThis['__playwright__binding__controller__'].addBinding(\"{name}\"{})\n}})();",
        if two_args { ", false" } else { "" }
    ))
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn add_binding_refuses_bad_parameters_and_scopes_other_worlds_away_from_main() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    // Both context parameters are refused, before the id is looked up.
    let e = c
        .page(
            "Runtime.addBinding",
            json!({"name": "wfX", "executionContextId": 1, "executionContextName": ""}),
        )
        .await
        .unwrap_err();
    assert_eq!(e["code"], -32602, "{e}");
    // An id that is no live context is refused.
    let e = c
        .page(
            "Runtime.addBinding",
            json!({"name": "wfX", "executionContextId": 987654}),
        )
        .await
        .unwrap_err();
    assert_eq!(e["code"], -32602, "{e}");
    // A missing name and a context id that is not an integer are malformed.
    let e = c.page("Runtime.addBinding", json!({})).await.unwrap_err();
    assert_eq!(e["code"], -32602, "{e}");
    let e = c
        .page(
            "Runtime.addBinding",
            json!({"name": "wfX", "executionContextId": "1"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e["code"], -32602, "{e}");
    // The empty name is an ordinary name: CDP does not judge it.
    c.page("Runtime.addBinding", json!({"name": ""}))
        .await
        .unwrap();
    // A binding scoped to another world is not a function in the main world.
    c.page(
        "Runtime.addBinding",
        json!({"name": "__puppeteer_utility_world__",
               "executionContextName": "__puppeteer_utility_world__"}),
    )
    .await
    .unwrap();
    assert_eq!(
        c.eval_value("typeof window.__puppeteer_utility_world__")
            .await,
        "undefined"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binding_calls_take_exactly_one_string_and_exposed_arguments_keep_their_kinds() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    c.page(
        "Runtime.addBinding",
        json!({"name": "__playwright__binding__"}),
    )
    .await
    .unwrap();
    c.page("Runtime.addBinding", json!({"name": "wfPing"}))
        .await
        .unwrap();
    c.clear_events();
    // Anything but exactly one string argument throws and reports nothing.
    for call in [
        "window.wfPing()",
        "window.wfPing(1)",
        r#"window.wfPing("a", "b")"#,
    ] {
        let r = c.eval(call).await;
        assert!(!r["exceptionDetails"].is_null(), "{call}: {r}");
    }
    assert!(c.events_named("Runtime.bindingCalled").is_empty());
    c.eval(r#"globalThis.wfPing("one")"#).await;
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls.len(), 1, "{:?}", c.event_names());
    assert_eq!(calls[0]["params"]["payload"], "one");

    // Exposed arguments: raw number and boolean, the special values v-tagged, a string raw.
    expose(&mut c, "wfA", false).await;
    c.clear_events();
    c.eval(r#"window.wfA(1, true, "s", null, NaN)"#).await;
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls.len(), 1, "{:?}", c.event_names());
    let wire: Value =
        serde_json::from_str(calls[0]["params"]["payload"].as_str().unwrap()).unwrap();
    assert_eq!(
        wire["serializedArgs"],
        json!([1, true, "s", {"v": "null"}, {"v": "NaN"}])
    );
    assert_eq!(wire["seq"], 1);

    // Sequence numbers count per name, from 1 at each expose.
    expose(&mut c, "wfB", false).await;
    c.clear_events();
    c.eval(r#"window.wfB("b")"#).await;
    c.eval(r#"window.wfA("a")"#).await;
    let seqs: Vec<Value> = c
        .events_named("Runtime.bindingCalled")
        .iter()
        .map(|e| {
            let w: Value = serde_json::from_str(e["params"]["payload"].as_str().unwrap()).unwrap();
            w["seq"].clone()
        })
        .collect();
    assert_eq!(seqs, vec![json!(1), json!(2)], "{:?}", c.event_names());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exposed_calls_are_outstanding_until_one_delivery() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    c.page(
        "Runtime.addBinding",
        json!({"name": "__playwright__binding__"}),
    )
    .await
    .unwrap();
    expose(&mut c, "wfA", false).await;
    c.eval(r#"window.wfA("x")"#).await;
    let deliver = |seq: u64| {
        format!(
            "globalThis['__playwright__binding__controller__'].deliverBindingResult({{\"name\":\"wfA\",\"seq\":{seq},\"result\":5}})"
        )
    };
    let r = c.eval(&deliver(1)).await;
    assert!(r["exceptionDetails"].is_null(), "{r}");
    // Delivered once: a second delivery, or one for a call never made, is a TypeError.
    let r = c.eval(&deliver(1)).await;
    assert!(!r["exceptionDetails"].is_null(), "{r}");
    let r = c.eval(&deliver(9)).await;
    assert!(!r["exceptionDetails"].is_null(), "{r}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binding_names_resolve_the_same_through_every_path_and_removal_keeps_the_function() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    c.page(
        "Runtime.addBinding",
        json!({"name": "__playwright__binding__"}),
    )
    .await
    .unwrap();
    c.page("Runtime.addBinding", json!({"name": "wfPing"}))
        .await
        .unwrap();
    // `globalThis.` and `window.` name the same binding for typeof and for the call.
    assert_eq!(c.eval_value("typeof globalThis.wfPing").await, "function");
    c.clear_events();
    c.eval(r#"globalThis.wfPing("g")"#).await;
    assert_eq!(c.events_named("Runtime.bindingCalled").len(), 1);
    // Runtime.removeBinding unsubscribes and never deletes the function.
    c.page("Runtime.removeBinding", json!({"name": "wfPing"}))
        .await
        .unwrap();
    assert_eq!(c.eval_value("typeof window.wfPing").await, "function");
    c.clear_events();
    c.eval(r#"window.wfPing("late")"#).await;
    assert!(c.events_named("Runtime.bindingCalled").is_empty());
    // The name form Playwright sends with `needsHandle` exposes too; a handle is refused.
    expose(&mut c, "wfC", true).await;
    assert_eq!(c.eval_value("typeof window.wfC").await, "function");
    let r = c
        .eval(r#"globalThis['__playwright__binding__controller__'].addBinding("wfH", true)"#)
        .await;
    assert!(!r["exceptionDetails"].is_null(), "{r}");
    assert_eq!(c.eval_value("typeof window.wfH").await, "undefined");
    // Runtime.removeBinding of an exposed name leaves it exposed and routed to the carrier.
    expose(&mut c, "wfA", false).await;
    c.page("Runtime.removeBinding", json!({"name": "wfA"}))
        .await
        .unwrap();
    assert_eq!(c.eval_value("typeof window.wfA").await, "function");
    c.clear_events();
    c.eval(r#"window.wfA("still")"#).await;
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls.len(), 1, "{:?}", c.event_names());
    assert_eq!(calls[0]["params"]["name"], "__playwright__binding__");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_document_keeps_persisted_bindings_and_drops_exposed_functions() {
    let fx = fixture(vec![
        ("/a", "text/html", page_html("<p>a</p>")),
        ("/b", "text/html", page_html("<p>b</p>")),
    ]);
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": fx.url("/a")}))
        .await
        .unwrap();
    c.page(
        "Runtime.addBinding",
        json!({"name": "__playwright__binding__"}),
    )
    .await
    .unwrap();
    c.page("Runtime.addBinding", json!({"name": "wfPersist"}))
        .await
        .unwrap();
    expose(&mut c, "wfGone", false).await;
    c.eval(r#"window.wfGone("first")"#).await;
    c.page("Page.navigate", json!({"url": fx.url("/b")}))
        .await
        .unwrap();
    assert_eq!(c.eval_value("typeof window.wfPersist").await, "function");
    assert_eq!(c.eval_value("typeof window.wfGone").await, "undefined");
    c.clear_events();
    c.eval(r#"window.wfPersist("again")"#).await;
    assert_eq!(c.events_named("Runtime.bindingCalled").len(), 1);
    // Exposing anew restarts the sequence numbers.
    expose(&mut c, "wfGone", false).await;
    c.clear_events();
    c.eval(r#"window.wfGone("second")"#).await;
    let calls = c.events_named("Runtime.bindingCalled");
    let wire: Value =
        serde_json::from_str(calls[0]["params"]["payload"].as_str().unwrap()).unwrap();
    assert_eq!(wire["seq"], 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dialogs_open_then_close_when_handled() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    c.clear_events();

    let err = c
        .page("Page.handleJavaScriptDialog", json!({"accept": true}))
        .await
        .unwrap_err();
    assert!(err["message"]
        .as_str()
        .unwrap()
        .contains("No dialog is showing"));

    // As in Chrome, the evaluation that opened a dialog does not answer until the dialog is handled.
    let alert = c
        .start(
            "Runtime.evaluate",
            json!({"expression": "alert(\"hello-dialog\")", "returnByValue": true}),
        )
        .await;
    c.wait_event("Page.javascriptDialogOpening").await;
    let opened = c.events_named("Page.javascriptDialogOpening");
    assert_eq!(opened.len(), 1, "{:?}", c.event_names());
    assert_eq!(opened[0]["params"]["message"], "hello-dialog");
    assert_eq!(opened[0]["params"]["type"], "alert");
    c.page("Page.handleJavaScriptDialog", json!({"accept": true}))
        .await
        .unwrap();
    c.finish(alert)
        .await
        .expect("the evaluation answers once the dialog is handled");
    let closed = c.events_named("Page.javascriptDialogClosed");
    assert_eq!(closed.len(), 1);
    assert_eq!(closed[0]["params"]["result"], true);
    // handled once: a second handle has nothing to act on
    assert!(c
        .page("Page.handleJavaScriptDialog", json!({"accept": true}))
        .await
        .is_err());

    // prompt: the supplied text is reported back
    c.clear_events();
    let prompt = c
        .start(
            "Runtime.evaluate",
            json!({"expression": "prompt(\"name?\", \"dflt\")", "returnByValue": true}),
        )
        .await;
    c.wait_event("Page.javascriptDialogOpening").await;
    assert_eq!(
        c.events_named("Page.javascriptDialogOpening")[0]["params"]["type"],
        "prompt"
    );
    assert_eq!(
        c.events_named("Page.javascriptDialogOpening")[0]["params"]["defaultPrompt"],
        "dflt"
    );
    c.page(
        "Page.handleJavaScriptDialog",
        json!({"accept": true, "promptText": "bob"}),
    )
    .await
    .unwrap();
    assert_eq!(c.finish(prompt).await.unwrap()["result"]["value"], "bob");
    assert_eq!(
        c.events_named("Page.javascriptDialogClosed")[0]["params"]["userInput"],
        "bob"
    );

    // an unhandled dialog is dismissed by navigation
    c.clear_events();
    let confirm = c
        .start(
            "Runtime.evaluate",
            json!({"expression": "confirm(\"sure?\")", "returnByValue": true}),
        )
        .await;
    c.wait_event("Page.javascriptDialogOpening").await;
    let _ = confirm;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    let closed = c.events_named("Page.javascriptDialogClosed");
    assert_eq!(closed.len(), 1);
    assert_eq!(closed[0]["params"]["result"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn set_document_content_replaces_the_document_and_reloads_lifecycle() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    c.clear_events();
    c.page(
        "Page.setDocumentContent",
        json!({"frameId": c.frame(), "html": "<html><body><p id=\"x\">fresh</p><script>console.log(\"inline\")</script></body></html>"}),
    )
    .await
    .unwrap();
    assert_eq!(
        c.eval_value("document.getElementById('x').textContent")
            .await,
        "fresh"
    );
    let names = c.event_names();
    assert!(
        names.contains(&"lifecycle:DOMContentLoaded".to_string()),
        "{names:?}"
    );
    assert!(names.contains(&"lifecycle:load".to_string()), "{names:?}");
    assert!(
        !names.contains(&"Page.frameNavigated".to_string()),
        "{names:?}"
    );
    assert_eq!(
        c.events_named("Runtime.consoleAPICalled")[0]["params"]["args"][0]["value"],
        "inline"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_a_target_destroys_its_execution_contexts() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page(
        "Page.createIsolatedWorld",
        json!({"frameId": c.frame(), "worldName": "util"}),
    )
    .await
    .unwrap();
    c.clear_events();
    let tid = c
        .session
        .clone()
        .unwrap()
        .trim_start_matches("WFS-")
        .to_string();
    c.call("Target.closeTarget", json!({"targetId": tid}))
        .await
        .unwrap();
    let destroyed = c.events_named("Runtime.executionContextDestroyed");
    assert!(
        destroyed.len() >= 2,
        "main + isolated context expected, got {:?}",
        c.event_names()
    );
    assert!(c
        .event_names()
        .contains(&"Target.targetDestroyed".to_string()));
    let _: &Value = &destroyed[0]["params"];
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn init_script_globals_are_visible_to_page_code_and_reset_per_document() {
    let fx = fixture(vec![("/p", "text/html", page_html("<p id=o>x</p>"))]);
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    // Playwright wraps init scripts in an arrow IIFE; the shape must run.
    let id = c
        .page(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({"source": "(() => {\n      window.__wf_init = \"ran-first\"\n    })();"}),
        )
        .await
        .unwrap()["identifier"]
        .as_str()
        .unwrap()
        .to_string();
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    assert_eq!(c.eval_value("window.__wf_init").await, "ran-first");
    c.page(
        "Page.removeScriptToEvaluateOnNewDocument",
        json!({"identifier": id}),
    )
    .await
    .unwrap();
    // a fresh document does not inherit the old document's globals
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    assert!(c.eval_value("window.__wf_init").await.is_null());
}

/// `UtilityScript.evaluate(isFunction, returnByValue, expression, argCount, ...args)` as Playwright
/// 1.61.1 sends it through `Runtime.callFunctionOn`, with the reply argument serialized as
/// `serializeAsCallArgument` writes it.
async fn utility_script_call(c: &mut Cdp, expression: &str, arg: Value) -> Value {
    let arguments = vec![
        json!({"objectId": "wf-utilityScript"}),
        json!({"value": true}),
        json!({"value": false}),
        json!({"value": expression}),
        json!({"value": 1}),
        json!({"value": arg}),
    ];
    c.page(
        "Runtime.callFunctionOn",
        json!({
            "functionDeclaration": "(utilityScript, ...args) => utilityScript.evaluate(...args)",
            "objectId": "wf-utilityScript",
            "arguments": arguments,
            "returnByValue": true,
            "awaitPromise": true,
            "userGesture": true,
        }),
    )
    .await
    .expect("callFunctionOn")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn playwright_delivery_settles_the_outstanding_call_once() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    c.page(
        "Runtime.addBinding",
        json!({"name": "__playwright__binding__"}),
    )
    .await
    .unwrap();
    expose(&mut c, "wfAdd", false).await;
    c.clear_events();
    c.eval(r#"window.wfAdd(2, 3)"#).await;
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls.len(), 1, "{:?}", c.event_names());
    let wire: Value =
        serde_json::from_str(calls[0]["params"]["payload"].as_str().unwrap()).unwrap();
    assert_eq!(wire["name"], "wfAdd");
    assert_eq!(wire["seq"], 1);
    // Playwright's reply: `arg => globalThis[controller].deliverBindingResult(arg)` with the
    // argument `{name, seq, result}` serialized as an object (`{o: [{k, v}]}`).
    let reply = |seq: u64| {
        json!({"o": [
            {"k": "name", "v": "wfAdd"},
            {"k": "seq", "v": seq},
            {"k": "result", "v": 5},
        ], "id": 1})
    };
    let expression =
        "arg => globalThis['__playwright__binding__controller__'].deliverBindingResult(arg)";
    let first = utility_script_call(&mut c, expression, reply(1)).await;
    assert!(
        first["exceptionDetails"].is_null(),
        "first delivery: {first}"
    );
    // The call is settled: a second delivery of the same call, and one for a call never made,
    // both throw.
    let second = utility_script_call(&mut c, expression, reply(1)).await;
    assert!(
        !second["exceptionDetails"].is_null(),
        "second delivery: {second}"
    );
    let never = utility_script_call(&mut c, expression, reply(9)).await;
    assert!(!never["exceptionDetails"].is_null(), "unmade call: {never}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bare_names_are_bindings_for_typeof_and_for_calls() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    c.page(
        "Runtime.addBinding",
        json!({"name": "__playwright__binding__"}),
    )
    .await
    .unwrap();
    c.page("Runtime.addBinding", json!({"name": "wfPing"}))
        .await
        .unwrap();
    expose(&mut c, "wfA", false).await;
    // `typeof <bare name>` agrees with the qualified form.
    assert_eq!(c.eval_value("typeof wfPing").await, "function");
    assert_eq!(c.eval_value("typeof wfA").await, "function");
    assert_eq!(c.eval_value("typeof window.wfA").await, "function");
    // `typeof undefined` is the value's own type.
    assert_eq!(c.eval_value("typeof undefined").await, "undefined");
    // A bare call reaches the binding model: one string notifies, anything else throws.
    c.clear_events();
    let r = c.eval(r#"wfPing("bare")"#).await;
    assert!(r["exceptionDetails"].is_null(), "{r}");
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls.len(), 1, "{:?}", c.event_names());
    assert_eq!(calls[0]["params"]["name"], "wfPing");
    assert_eq!(calls[0]["params"]["payload"], "bare");
    let r = c.eval(r#"wfPing("a", "b")"#).await;
    assert!(!r["exceptionDetails"].is_null(), "{r}");
    assert_eq!(c.events_named("Runtime.bindingCalled").len(), 1);
    // A bare exposed call is numbered and sent to the carrier with its kinds.
    c.clear_events();
    c.eval(r#"wfA(1, "s")"#).await;
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls.len(), 1, "{:?}", c.event_names());
    let wire: Value =
        serde_json::from_str(calls[0]["params"]["payload"].as_str().unwrap()).unwrap();
    assert_eq!(wire["name"], "wfA");
    assert_eq!(wire["seq"], 1);
    assert_eq!(wire["serializedArgs"], json!([1, "s"]));
    // Removing a V8 binding keeps the function and silences its calls.
    c.page("Runtime.removeBinding", json!({"name": "wfPing"}))
        .await
        .unwrap();
    assert_eq!(c.eval_value("typeof wfPing").await, "function");
    c.clear_events();
    let r = c.eval(r#"wfPing("after")"#).await;
    assert!(r["exceptionDetails"].is_null(), "{r}");
    assert!(c.events_named("Runtime.bindingCalled").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn undefined_and_null_arguments_keep_their_kinds() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    c.page(
        "Runtime.addBinding",
        json!({"name": "__playwright__binding__"}),
    )
    .await
    .unwrap();
    expose(&mut c, "wfU", false).await;
    c.clear_events();
    c.eval(r#"wfU(undefined, null, -0, "x")"#).await;
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls.len(), 1, "{:?}", c.event_names());
    let wire: Value =
        serde_json::from_str(calls[0]["params"]["payload"].as_str().unwrap()).unwrap();
    assert_eq!(
        wire["serializedArgs"],
        json!([{"v": "undefined"}, {"v": "null"}, {"v": "-0"}, "x"]),
        "{wire}"
    );
}

/// The wire message of the last exposed call, parsed.
fn last_wire(c: &Cdp) -> Value {
    let calls = c.events_named("Runtime.bindingCalled");
    let last = calls.last().expect("an exposed call was sent");
    serde_json::from_str(last["params"]["payload"].as_str().unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binding_arguments_keep_the_value_the_page_computes() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    c.page(
        "Runtime.addBinding",
        json!({"name": "__playwright__binding__"}),
    )
    .await
    .unwrap();
    c.page("Runtime.addBinding", json!({"name": "wfP"}))
        .await
        .unwrap();
    expose(&mut c, "wfA", false).await;
    // A V8 binding receives the string the concatenation computes, whatever its operands.
    c.clear_events();
    let r = c.eval(r#"window.wfP("a" + "b")"#).await;
    assert!(r["exceptionDetails"].is_null(), "{r}");
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls.len(), 1, "{:?}", c.event_names());
    assert_eq!(calls[0]["params"]["payload"], "ab");
    c.clear_events();
    let r = c.eval(r#"const n3 = 5; wfP("v" + n3)"#).await;
    assert!(r["exceptionDetails"].is_null(), "{r}");
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls.len(), 1, "{:?}", c.event_names());
    assert_eq!(calls[0]["params"]["payload"], "v5");
    // An exposed call sends the concatenated string as a raw string.
    c.clear_events();
    c.eval(r#"wfA("a" + "b")"#).await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!(["ab"]));
    // Addition of two numbers is numeric.
    c.clear_events();
    c.eval(r#"wfA(1 + 2)"#).await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!([3]));
    // A function, an arrow function: serialized as null, not as its body.
    c.clear_events();
    c.eval(r#"wfA(function () { return 1; })"#).await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!([null]));
    c.clear_events();
    c.eval(r#"window.wfA(() => 1)"#).await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!([null]));
    // Array and object literals: the id is taken before the members are visited.
    c.clear_events();
    c.eval(r#"wfA([1, 2])"#).await;
    assert_eq!(
        last_wire(&c)["serializedArgs"],
        json!([{"a": [1, 2], "id": 1}])
    );
    c.clear_events();
    c.eval(r#"wfA({a: 1})"#).await;
    assert_eq!(
        last_wire(&c)["serializedArgs"],
        json!([{"o": [{"k": "a", "v": 1}], "id": 1}])
    );
    // Nested literals take their ids in visiting order.
    c.clear_events();
    c.eval(r#"wfA([{b: "t"}, [2]])"#).await;
    assert_eq!(
        last_wire(&c)["serializedArgs"],
        json!([{"a": [{"o": [{"k": "b", "v": "t"}], "id": 2}, {"a": [2], "id": 3}], "id": 1}])
    );
}

/// A binding argument read from the page (the DOM, the location, the window) carries the value the
/// page's own read gives, and its kind: a V8 binding gets one string, an exposed call the raw form.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binding_arguments_read_the_page_as_the_page_reads_it() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    c.page(
        "Runtime.addBinding",
        json!({"name": "__playwright__binding__"}),
    )
    .await
    .unwrap();
    c.page("Runtime.addBinding", json!({"name": "wfP"}))
        .await
        .unwrap();
    expose(&mut c, "wfA", false).await;
    c.eval(r#"document.title = "Webfold Parity""#).await;
    c.clear_events();
    let r = c.eval(r#"wfP(document.title)"#).await;
    assert!(r["exceptionDetails"].is_null(), "{r}");
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls.len(), 1, "{:?}", c.event_names());
    assert_eq!(calls[0]["params"]["payload"], "Webfold Parity");
    let href = c.eval_value("location.href").await;
    c.clear_events();
    let r = c.eval(r#"wfP(location.href)"#).await;
    assert!(r["exceptionDetails"].is_null(), "{r}");
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls.len(), 1, "{:?}", c.event_names());
    assert_eq!(calls[0]["params"]["payload"], href);
    // Exposed calls keep the raw string and the raw number of the page's reads.
    c.clear_events();
    c.eval(r#"wfA(location.href, window.innerWidth)"#).await;
    assert_eq!(
        last_wire(&c)["serializedArgs"],
        json!([href, 1920]),
        "{}",
        last_wire(&c)
    );
    c.clear_events();
    c.eval(r#"wfA(document.title)"#).await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!(["Webfold Parity"]));
}

/// A page global keeps the kind of the value assigned to it: a string stays a string, and `null`
/// and `undefined` stay distinct from each other and from the text "null".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn page_globals_keep_the_kind_of_their_value() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    c.page(
        "Runtime.addBinding",
        json!({"name": "__playwright__binding__"}),
    )
    .await
    .unwrap();
    c.page("Runtime.addBinding", json!({"name": "wfP"}))
        .await
        .unwrap();
    expose(&mut c, "wfA", false).await;
    c.eval(r#"window.g1 = "5""#).await;
    c.eval(r#"window.g2 = "true""#).await;
    c.eval("window.g4 = undefined").await;
    c.eval("window.wfG = null").await;
    c.eval("window.n = 7").await;
    // Ordinary reads see the same kinds: a string global is a string, the nullish ones unset.
    assert_eq!(c.eval_value("typeof window.g1").await, "string");
    assert_eq!(c.eval_value("typeof window.g4").await, "undefined");
    // `typeof null` is "object", as in Chrome
    assert_eq!(c.eval_value("typeof window.wfG").await, "object");
    assert_eq!(c.eval_value("typeof window.n").await, "number");
    // A V8 binding receives a string global that holds "5" or "true" as one string.
    c.clear_events();
    let r = c.eval(r#"wfP(window.g1)"#).await;
    assert!(r["exceptionDetails"].is_null(), "{r}");
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls.len(), 1, "{:?}", c.event_names());
    assert_eq!(calls[0]["params"]["payload"], "5");
    c.clear_events();
    let r = c.eval(r#"wfP(window.g2)"#).await;
    assert!(r["exceptionDetails"].is_null(), "{r}");
    let calls = c.events_named("Runtime.bindingCalled");
    assert_eq!(calls[0]["params"]["payload"], "true");
    // An exposed call sends each global as the kind it holds.
    c.clear_events();
    c.eval(r#"wfA(window.g1)"#).await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!(["5"]));
    c.clear_events();
    c.eval(r#"wfA(window.g4)"#).await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!([{"v": "undefined"}]));
    c.clear_events();
    c.eval(r#"wfA(window.wfG)"#).await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!([{"v": "null"}]));
    c.clear_events();
    c.eval(r#"wfA(window.n)"#).await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!([7]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binding_arguments_that_cannot_be_evaluated_are_thrown_never_lost() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    c.page(
        "Runtime.addBinding",
        json!({"name": "__playwright__binding__"}),
    )
    .await
    .unwrap();
    c.page("Runtime.addBinding", json!({"name": "wfP"}))
        .await
        .unwrap();
    expose(&mut c, "wfA", false).await;
    // The interpreter evaluates what the page computes, so these calls are real calls (Chrome
    // runs them too): a V8 binding gets its one string, an exposed function a numbered wire message.
    c.clear_events();
    for call in ["wfP(String(3))", r#"window.wfP(JSON.stringify({a: 1}))"#] {
        let r = c.eval(call).await;
        assert!(r["exceptionDetails"].is_null(), "{call}: {r}");
    }
    let payloads: Vec<String> = c
        .events_named("Runtime.bindingCalled")
        .iter()
        .map(|e| e["params"]["payload"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(payloads, ["3", r#"{"a":1}"#]);
    c.clear_events();
    c.eval("wfA(String(3))").await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!(["3"]));
    assert_eq!(last_wire(&c)["seq"], 1);
    c.eval(r#"window.wfA(JSON.stringify({a: 1}))"#).await;
    assert_eq!(last_wire(&c)["seq"], 2);
    c.eval("wfA(1.5)").await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!([1.5]));
    assert_eq!(c.eval_value("typeof wfP").await, "function");
    // delivering a call that is not outstanding is still an error
    let r = c
        .eval(r#"globalThis['__playwright__binding__controller__'].deliverBindingResult({"name":"wfA","seq":99,"result":5})"#)
        .await;
    assert!(!r["exceptionDetails"].is_null(), "{r}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn add_binding_refuses_a_negative_context_id() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    let e = c
        .page(
            "Runtime.addBinding",
            json!({"name": "wfNeg", "executionContextId": -1}),
        )
        .await
        .unwrap_err();
    assert_eq!(e["code"], -32602, "{e}");
    assert_eq!(c.eval_value("typeof window.wfNeg").await, "undefined");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn locals_send_the_literal_they_were_declared_with() {
    let addr = start_server().await;
    let mut c = enabled_page(addr).await;
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    c.page(
        "Runtime.addBinding",
        json!({"name": "__playwright__binding__"}),
    )
    .await
    .unwrap();
    expose(&mut c, "wfA", false).await;
    // An object, an array, a null, an undefined and a number, each held in a local.
    c.clear_events();
    c.eval(r#"const o = {a: 1}; wfA(o)"#).await;
    assert_eq!(
        last_wire(&c)["serializedArgs"],
        json!([{"o": [{"k": "a", "v": 1}], "id": 1}])
    );
    c.clear_events();
    c.eval(r#"const xs = [7]; wfA(xs)"#).await;
    assert_eq!(
        last_wire(&c)["serializedArgs"],
        json!([{"a": [7], "id": 1}])
    );
    c.clear_events();
    c.eval(r#"const q = null; wfA(q)"#).await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!([{"v": "null"}]));
    c.clear_events();
    c.eval(r#"let u; wfA(u)"#).await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!([{"v": "undefined"}]));
    c.clear_events();
    c.eval(r#"const n = 5; const s = "x" + "y"; wfA(n, s)"#)
        .await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!([5, "xy"]));
    // A local read from the page is a snapshot of its value at the declaration, not a literal.
    c.clear_events();
    c.eval(r#"window.wfGv = 1; const v = window.wfGv; window.wfGv = 2; wfA(v)"#)
        .await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!([1]));
    // A later evaluation reuses slot 0 for a local read from the page: it sends that value, not
    // the literal the earlier evaluation declared in its slot 0.
    c.eval(r#"const first = {a: 1};"#).await;
    c.clear_events();
    c.eval(r#"window.wfGv = 7; const p = window.wfGv; wfA(p)"#)
        .await;
    assert_eq!(last_wire(&c)["serializedArgs"], json!([7]));
}
