//! The interpreter trace (`Engine::set_js_trace`, `WEBFOLD_JS_TRACE`, `--js-trace`): `[js-trace]` lines on the page
//! console for exceptions thrown, caught and rejected, for modules that failed, and (separately) for calls.

mod common;
use common::*;
use serde_json::json;
use webfold::engine::{parse_js_trace, Engine, JS_TRACE_CALLS, JS_TRACE_THROW};

const PAGE: &str =
    r#"<!doctype html><html><body><script type="module" src="/m.js"></script></body></html>"#;
const MODULE: &str = r#"function inner() { throw new Error("swallowed"); }
function outer() { inner(); }
try { outer(); } catch (e) {}
Promise.reject(new Error("rejected")).catch(function () {});
try { throw 42; } catch (e) {}
"#;
const BROKEN: &str = "import { nope } from \"./leaf.js\";\n";

async fn trace_lines(flags: u8, routes: Vec<(&'static str, &'static str, String)>) -> Vec<String> {
    let fx = fixture(routes);
    let mut engine = Engine::new();
    engine.set_js_trace(flags);
    let addr = start_server_with(engine).await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Page.enable", json!({})).await.unwrap();
    c.page("Runtime.enable", json!({})).await.unwrap();
    c.page("Page.navigate", json!({"url": fx.url("/p.html")}))
        .await
        .unwrap();
    c.settle(300).await;
    c.events_named("Runtime.consoleAPICalled")
        .iter()
        .filter(|e| e["params"]["type"] == "debug")
        .filter_map(|e| e["params"]["args"][0]["value"].as_str().map(str::to_string))
        .filter(|l| l.starts_with("[js-trace]"))
        .collect()
}

fn routes(module: &str) -> Vec<(&'static str, &'static str, String)> {
    vec![
        ("/p.html", "text/html", PAGE.to_string()),
        ("/m.js", "text/javascript", module.to_string()),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_exception_trace_shows_swallowed_errors_rejections_and_thrown_values() {
    let lines = trace_lines(JS_TRACE_THROW, routes(MODULE)).await;
    let all = lines.join("\n");
    assert!(
        all.contains("caught Error: swallowed\n    at inner ("),
        "{all}"
    );
    assert!(all.contains("    at outer ("), "{all}");
    assert!(all.contains("promise rejected: Error: rejected"), "{all}");
    assert!(all.contains("throw 42"), "{all}");
    assert!(all.contains("caught 42"), "{all}");
    assert!(
        !all.contains("call inner"),
        "calls are traced only on request: {all}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_call_trace_lists_calls_with_depth_and_caller() {
    let lines = trace_lines(JS_TRACE_CALLS, routes(MODULE)).await;
    let all = lines.join("\n");
    assert!(all.contains("call outer depth=1"), "{all}");
    assert!(all.contains("call inner depth=2 from outer ("), "{all}");
    assert!(
        !all.contains("caught"),
        "exceptions are traced only on request: {all}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_module_that_fails_to_evaluate_is_traced() {
    let mut r = routes("import { nope } from \"./leaf.js\";\n");
    r.push((
        "/leaf.js",
        "text/javascript",
        "export const x = 1;".to_string(),
    ));
    let _ = BROKEN;
    let lines = trace_lines(JS_TRACE_THROW, r).await;
    let all = lines.join("\n");
    assert!(all.contains("module "), "{all}");
    assert!(
        all.contains("does not provide an export named 'nope'"),
        "{all}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_flags_no_trace() {
    assert!(trace_lines(0, routes(MODULE)).await.is_empty());
}

#[test]
fn trace_flags_parse() {
    assert_eq!(parse_js_trace(None), 0);
    assert_eq!(parse_js_trace(Some("throw")), JS_TRACE_THROW);
    assert_eq!(parse_js_trace(Some("calls")), JS_TRACE_CALLS);
    assert_eq!(
        parse_js_trace(Some("throw,calls")),
        JS_TRACE_THROW | JS_TRACE_CALLS
    );
    assert_eq!(parse_js_trace(Some("all")), JS_TRACE_THROW | JS_TRACE_CALLS);
    assert_eq!(parse_js_trace(Some("nonsense")), 0);
}
