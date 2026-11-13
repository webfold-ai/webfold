//! Memory is bounded as well as time: closure cycles are reclaimed, appending stops at the length caps, and a run that
//! allocates what nothing reclaims is stopped by the memory allowance. See `docs/interpreter-limits.md`.
//!
//! The tests run the interpreter in this process and read its resident set, so they set a small allowance (the
//! environment variable is read when an interpreter is made) before any page exists, and they run one at a time.

mod common;
use common::*;
use serde_json::{json, Value};
use std::sync::{Mutex, Once};
use std::time::Instant;

static SERIAL: Mutex<()> = Mutex::new(());
static ALLOWANCE: Once = Once::new();

/// A page whose engine has `budget_ms` of time and 512 MiB of memory allowance per entry.
async fn page_with_budget(budget_ms: u64) -> Cdp {
    ALLOWANCE.call_once(|| std::env::set_var("WEBFOLD_JS_MEMORY_MB", "512"));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let mut engine = webfold::engine::Engine::new();
    engine.set_js_budget_ms(budget_ms);
    tokio::spawn(webfold::cdp::serve_listener(engine, listener));
    let mut c = Cdp::with_page(addr).await;
    c.page("Runtime.enable", json!({})).await.expect("enable");
    c
}

async fn evaluate(c: &mut Cdp, expr: &str) -> Value {
    c.page(
        "Runtime.evaluate",
        json!({"expression": expr, "returnByValue": true}),
    )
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

fn value(r: &Value) -> Value {
    assert!(r.get("exceptionDetails").is_none(), "{r}");
    r["result"]["value"].clone()
}

/// The resident set of this process in KiB (Linux): the interpreter runs in-process under these tests.
fn rss_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("VmRSS:").map(str::to_string))
        })
        .and_then(|l| l.split_whitespace().next().and_then(|n| n.parse().ok()))
        .unwrap_or(0)
}

/// Ten million iterations that each make garbage (an object, an array, a string, a closure, a call) must not grow the
/// process: what an iteration allocates is freed when the iteration ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ten_million_iterations_that_allocate_do_not_grow_memory() {
    let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut c = page_with_budget(0).await;
    let code = |n: u32| {
        format!(
            "(()=>{{let s=0;for(let i=0;i<{n};i++){{const o={{a:i,b:[i,i+1],c:'k'+i}};const f=()=>o.a;s+=f()+o.b.length+o.c.length}}return s}})()"
        )
    };
    // warm up: the world, the allocator and the entry thread's stack settle
    evaluate(&mut c, &code(500_000)).await;
    let before = rss_kib();
    let start = Instant::now();
    let r = evaluate(&mut c, &code(10_000_000)).await;
    eprintln!("10,000,000 allocating iterations: {:?}", start.elapsed());
    assert!(r.get("exceptionDetails").is_none(), "{r}");
    let grew = rss_kib().saturating_sub(before);
    eprintln!("resident set grew by {grew} KiB");
    assert!(
        grew < 150_000,
        "10M iterations of garbage grew RSS by {grew} KiB"
    );
}

/// Appending in a loop is stopped by the size cap, not by the machine: the array, the string, and the run stay bounded.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn growth_by_appending_stops_at_the_length_caps() {
    let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut c = page_with_budget(120_000).await;
    let before = rss_kib();
    let r = evaluate(
        &mut c,
        "(()=>{const a=[];try{for(;;)a.push(0)}catch(e){return [e.name,e.message,a.length]}})()",
    )
    .await;
    assert_eq!(
        value(&r),
        json!(["RangeError", "Invalid array length", 16_777_216]),
        "{r}"
    );
    let r = evaluate(
        &mut c,
        "(()=>{let s='x';try{for(;;)s+=s}catch(e){return [e.name,e.message,s.length]}})()",
    )
    .await;
    assert_eq!(value(&r)[0], json!("RangeError"), "{r}");
    let r = evaluate(
        &mut c,
        "(()=>{try{new Array(4e9)}catch(e){return e.name}})()",
    )
    .await;
    assert_eq!(value(&r), json!("RangeError"));
    let grew = rss_kib().saturating_sub(before);
    eprintln!("resident set grew by {grew} KiB");
    assert!(grew < 1_200_000, "RSS grew by {grew} KiB");
    // and the page is still usable
    let r = evaluate(&mut c, "[1,2,3].length").await;
    assert_eq!(value(&r), json!(3));
}

/// A cycle nothing reclaims (an object that holds itself) is still bounded: the run is stopped by the memory allowance
/// long before the machine notices, the page stays usable, and the next entry starts from a clean allowance.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_loop_that_leaks_cycles_is_stopped_by_the_memory_allowance() {
    let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut c = page_with_budget(120_000).await;
    let before = rss_kib();
    let start = Instant::now();
    let r = evaluate(
        &mut c,
        "(()=>{for(let i=0;;i++){const o={pad:[i,i,i,i,i,i,i,i]};o.self=o}})()",
    )
    .await;
    eprintln!("stopped after {:?}", start.elapsed());
    assert!(
        error_text(&r).contains("Script execution memory limit exceeded"),
        "{r}"
    );
    let grew = rss_kib().saturating_sub(before);
    eprintln!("resident set grew by {grew} KiB");
    assert!(
        grew < 1_500_000,
        "RSS grew by {grew} KiB with a 512 MiB allowance"
    );
    let r = evaluate(&mut c, "[1,2,3].length").await;
    assert_eq!(value(&r), json!(3));
}

/// A closure kept in its own scope is garbage once the scope is left: 1,000,000 of them cost nothing that stays, for
/// every way a scope can be made (block, function call, loop body, `catch`) and every way a closure can be kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closures_that_stay_in_their_scope_are_freed() {
    let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut c = page_with_budget(0).await;
    let shapes = [
        ("arrow in a loop body", "(()=>{let s=0;for(let i=0;i<N;i++){const f=()=>i;s+=f()}return s})()"),
        ("call that makes a closure", "(()=>{let s=0;function g(x){const f=()=>x;return f()}for(let i=0;i<N;i++){s+=g(i)}return s})()"),
        ("closure and object", "(()=>{let s=0;for(let i=0;i<N;i++){const o={a:i};const f=()=>o.a;s+=f()}return s})()"),
        ("closure inside an object", "(()=>{let s=0;for(let i=0;i<N;i++){const o={a:i,m(){return this.a}};s+=o.m()}return s})()"),
        ("named inner function", "(()=>{let s=0;for(let i=0;i<N;i++){function h(){return i}s+=h()}return s})()"),
        ("catch scope", "(()=>{let s=0;for(let i=0;i<N;i++){try{throw i}catch(e){const f=()=>e;s+=f()}}return s})()"),
        ("recursive local function", "(()=>{let s=0;function g(n){const r=m=>m?r(m-1)+1:0;return r(n)}for(let i=0;i<N;i++){s+=g(3)}return s})()"),
    ];
    // warm up
    evaluate(
        &mut c,
        "(()=>{let s=0;for(let i=0;i<200000;i++){const f=()=>i;s+=f()}return s})()",
    )
    .await;
    for (shape, code) in shapes {
        let before = rss_kib();
        let r = evaluate(&mut c, &code.replace('N', "1000000")).await;
        assert!(r.get("exceptionDetails").is_none(), "{shape}: {r}");
        let grew = rss_kib().saturating_sub(before);
        eprintln!("{shape}: resident set grew by {grew} KiB");
        assert!(
            grew < 120_000,
            "{shape}: 1,000,000 iterations grew RSS by {grew} KiB"
        );
    }
    // a closure that does escape keeps its scope, and what it sees is intact
    let r = evaluate(
        &mut c,
        "(()=>{const fs=[];for(let i=0;i<3;i++){const o={n:i};const f=()=>o.n*10;fs.push(f)}return fs.map(f=>f()).join()})()",
    )
    .await;
    assert_eq!(value(&r), json!("0,10,20"));
    let r = evaluate(
        &mut c,
        "(()=>{function mk(){let n=0;const inc=()=>++n;const get=()=>n;return {inc,get}}const a=mk(),b=mk();a.inc();a.inc();b.inc();return [a.get(),b.get()].join()})()",
    )
    .await;
    assert_eq!(value(&r), json!("2,1"));
    let r = evaluate(
        &mut c,
        "(()=>{let keep;{const x=41;const f=()=>x+1;keep=f}return keep()})()",
    )
    .await;
    assert_eq!(value(&r), json!(42));
    let r = evaluate(
        &mut c,
        "(()=>{let h;function g(){const secret=7;h={get:()=>secret}}g();return h.get()})()",
    )
    .await;
    assert_eq!(value(&r), json!(7));
}
