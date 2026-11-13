//! The interpreter's fast paths (slot-indexed scopes with identifier hints, number arithmetic, array and object member
//! access, in-place `push`/`pop`, ASCII strings) must not change what a script computes. Each expression in
//! `tests/data/interp_fastpaths.json` aims at one way a fast path could go wrong (a closure per loop iteration, a name
//! shadowed after it was resolved, `arguments`, a frozen object, ...). The expected values are what V8 (Node 22)
//! answers; the same expressions give the same answers in Chromium 1243 through `js-expr-parity --exprs`.
//! (Direct `eval` that reads `arguments` or declares a `var` in the calling function is left out: `eval` here always runs in
//! the global scope, which is a limit of its own and has nothing to do with the fast paths.)

mod common;
use common::*;
use serde_json::{json, Value};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fast_paths_agree_with_v8() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("data/interp_fastpaths.json")).expect("cases");
    assert!(cases.len() >= 50, "{}", cases.len());
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Runtime.enable", json!({})).await.expect("enable");
    let mut wrong = Vec::new();
    for case in &cases {
        let expr = case["expr"].as_str().expect("expr");
        let r = c
            .page(
                "Runtime.evaluate",
                json!({"expression": expr, "returnByValue": true}),
            )
            .await
            .expect("evaluate");
        let got = if r.get("exceptionDetails").is_some() {
            json!(format!(
                "ERR: {}",
                r["exceptionDetails"]["exception"]["description"]
            ))
        } else {
            r["result"]["value"].clone()
        };
        if got != case["v8"] {
            wrong.push(format!(
                "{expr}\n    V8: {}\n    webfold: {got}",
                case["v8"]
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} differ from V8:\n{}",
        wrong.len(),
        cases.len(),
        wrong.join("\n")
    );
}

/// Debugging aid: `PROBE_FILE=exprs.json cargo test --release --test interp_fastpaths probe -- --ignored --nocapture`
/// evaluates each expression of a JSON array and prints the result (nothing is asserted).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "probe: prints results"]
async fn probe() {
    let Ok(path) = std::env::var("PROBE_FILE") else {
        return;
    };
    let exprs: Vec<String> =
        serde_json::from_str(&std::fs::read_to_string(path).expect("read")).expect("json");
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Runtime.enable", json!({})).await.expect("enable");
    for expr in exprs {
        let t = std::time::Instant::now();
        let r = c
            .page(
                "Runtime.evaluate",
                json!({"expression": expr, "returnByValue": true}),
            )
            .await
            .expect("evaluate");
        let got = if r.get("exceptionDetails").is_some() {
            format!("ERR {}", r["exceptionDetails"]["exception"]["description"])
        } else {
            r["result"]["value"].to_string()
        };
        let rss = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("VmRSS:"))
                    .map(str::to_string)
            })
            .unwrap_or_default();
        eprintln!(
            "PROBE {:>8.1}ms  {expr}\n      => {got}   [{rss}]",
            t.elapsed().as_secs_f64() * 1000.0
        );
    }
}
