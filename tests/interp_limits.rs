//! The interpreter's limits: the wall-clock budget instead of a step cap, the call depth, and the nesting caps of the
//! parser and of JSON. See `docs/interpreter-limits.md`.

mod common;
use common::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// A CDP server whose engine has `budget_ms` as its per-entry script budget, and a page attached to it.
async fn page_with_budget(budget_ms: u64) -> Cdp {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let mut engine = webfold::engine::Engine::new();
    engine.set_js_budget_ms(budget_ms);
    tokio::spawn(webfold::cdp::serve_listener(engine, listener));
    let mut c = Cdp::with_page(addr).await;
    c.page("Runtime.enable", json!({})).await.expect("enable");
    c
}

/// `Runtime.evaluate` of `expr`: the whole response, so a test can read `result` and `exceptionDetails`.
async fn evaluate(c: &mut Cdp, expr: &str) -> Value {
    c.page("Runtime.evaluate", json!({"expression": expr, "returnByValue": true}))
        .await
        .unwrap_or_else(|e| panic!("{expr}: {e}"))
}

fn error_text(r: &Value) -> String {
    r["exceptionDetails"]["exception"]["description"]
        .as_str()
        .or_else(|| r["exceptionDetails"]["text"].as_str())
        .unwrap_or("")
        .to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_endless_loop_hits_the_time_budget_and_the_page_stays_usable() {
    let mut c = page_with_budget(200).await;
    let start = Instant::now();
    let r = evaluate(&mut c, "while(true){}").await;
    let took = start.elapsed();
    assert!(error_text(&r).contains("Script execution budget exceeded"), "{r}");
    assert!(took >= Duration::from_millis(150), "stopped before the budget: {took:?}");
    assert!(took < Duration::from_secs(5), "took {took:?} for a 200 ms budget");
    // the session and the page still work, and keep their globals
    let r = evaluate(&mut c, "var after = 41; after + 1").await;
    assert_eq!(r["result"]["value"], json!(42), "{r}");
    let r = evaluate(&mut c, "after").await;
    assert_eq!(r["result"]["value"], json!(41), "{r}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn page_code_cannot_catch_the_budget_abort() {
    let mut c = page_with_budget(200).await;
    for expr in [
        "try { while(true){} } catch (e) { 'caught' }",
        "try { for(;;){} } catch (e) { 'caught' } finally { 'finally' }",
        "(()=>{ try { for(;;){} } finally { for(;;){} } })()",
        "Promise.resolve().then(()=>{ for(;;){} }).catch(()=>'caught')",
    ] {
        let r = evaluate(&mut c, expr).await;
        assert!(error_text(&r).contains("Script execution budget exceeded"), "{expr}: {r}");
    }
    let r = evaluate(&mut c, "1+1").await;
    assert_eq!(r["result"]["value"], json!(2), "{r}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_catastrophic_regex_is_aborted() {
    let mut c = page_with_budget(300).await;
    let start = Instant::now();
    let r = evaluate(&mut c, "/^(a+)+$/.test('a'.repeat(40)+'b')").await;
    assert!(error_text(&r).contains("Script execution budget exceeded"), "{r}");
    assert!(start.elapsed() < Duration::from_secs(10), "took {:?}", start.elapsed());
    let r = evaluate(&mut c, "/^(a+)+$/.test('aaaa')").await;
    assert_eq!(r["result"]["value"], json!(true), "{r}");
}

/// A loop of 3,000,000 iterations used to die at the fixed 3,000,000-step cap (about 500,000 iterations).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn three_million_iterations_finish_inside_the_budget() {
    let mut c = page_with_budget(120_000).await;
    let start = Instant::now();
    let r = evaluate(&mut c, "(()=>{let s=0;for(let i=0;i<3000000;i++){s+=i}return s})()").await;
    eprintln!("3,000,000 iterations: {:?}", start.elapsed());
    assert_eq!(r["result"]["value"], json!(4_499_998_500_000u64), "{r}");
}

/// A budget of 0 is no limit at all; the default is 30 s.
#[test]
fn the_budget_defaults_to_thirty_seconds_and_is_settable() {
    let mut engine = webfold::engine::Engine::new();
    if std::env::var(webfold::cdp::js_budget::ENV_VAR).is_err() {
        assert_eq!(engine.js_budget_ms(), 30_000);
    }
    engine.set_js_budget_ms(200);
    assert_eq!(engine.js_budget_ms(), 200);
}
