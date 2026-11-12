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

// ───────────────────────────── call depth ─────────────────────────────

fn value(r: &Value) -> Value {
    assert!(r.get("exceptionDetails").is_none(), "{r}");
    r["result"]["value"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recursion_five_thousand_deep_returns() {
    let mut c = page_with_budget(60_000).await;
    let r = evaluate(&mut c, "(()=>{function f(n){return n?1+f(n-1):0} return f(5000)})()").await;
    assert_eq!(value(&r), json!(5000));
    // the whole depth the limit allows, for a trivial function
    let r = evaluate(&mut c, "(()=>{function f(n){return n?1+f(n-1):0} return f(9000)})()").await;
    assert_eq!(value(&r), json!(9000));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn infinite_recursion_is_a_catchable_range_error_and_the_interpreter_keeps_working() {
    let mut c = page_with_budget(60_000).await;
    let r = evaluate(
        &mut c,
        "(()=>{let depth=0;function f(){depth++;return 1+f()} try{f()}catch(e){return [e instanceof RangeError, e.message, depth>1000]}})()",
    )
    .await;
    assert_eq!(value(&r), json!([true, "Maximum call stack size exceeded", true]));
    // uncaught: an error report, not a crash
    let r = evaluate(&mut c, "function g(){g()} g()").await;
    assert!(error_text(&r).contains("RangeError"), "{r}");
    // a method recursion and a recursion through a builtin's callback hit the same wall
    let r = evaluate(
        &mut c,
        "(()=>{const o={m(){return this.m()}};try{o.m()}catch(e){return e.name}})()",
    )
    .await;
    assert_eq!(value(&r), json!("RangeError"));
    let r = evaluate(&mut c, "(()=>{function h(){return [1].map(h)} try{h()}catch(e){return e.name}})()").await;
    assert_eq!(value(&r), json!("RangeError"));
    let r = evaluate(&mut c, "[1,2,3].map(x=>x*2).join()").await;
    assert_eq!(value(&r), json!("2,4,6"));
}

// ───────────────────────────── hostile nesting ─────────────────────────────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deeply_nested_source_is_a_syntax_error_not_a_crash() {
    let mut c = page_with_budget(60_000).await;
    for (name, src) in [
        ("parentheses", "'('.repeat(100000)"),
        ("brackets", "'['.repeat(100000)"),
        ("objects", "'({a:'.repeat(20000)"),
        ("blocks", "'{'.repeat(20000)"),
        ("a long chain", "'1+'.repeat(20000)+'1'"),
        ("a long member chain", "'a'+'.b'.repeat(20000)"),
        ("right-associative", "'2**'.repeat(20000)+'2'"),
    ] {
        // the hostile text is built in the page and compiled with indirect eval: a SyntaxError the page can catch
        let expr = format!("(()=>{{try{{(0,eval)({src});return 'no error'}}catch(e){{return e.name}}}})()");
        let started = Instant::now();
        let r = evaluate(&mut c, &expr).await;
        eprintln!("{name}: {:?}", started.elapsed());
        assert_eq!(value(&r), json!("SyntaxError"), "{name}");
    }
    // and as the script text itself
    let r = c
        .page("Runtime.evaluate", json!({"expression": "(".repeat(100_000)}))
        .await
        .expect("evaluate");
    assert!(error_text(&r).contains("SyntaxError"), "{r}");
    let r = evaluate(&mut c, "'['.repeat(10).length").await;
    assert_eq!(value(&r), json!(10));
    // ordinary nesting still parses
    let r = evaluate(&mut c, &format!("{}1{}", "(".repeat(300), ")".repeat(300))).await;
    assert_eq!(value(&r), json!(1));
    let r = evaluate(&mut c, &format!("JSON.stringify({}1{})", "[".repeat(300), "]".repeat(300))).await;
    assert_eq!(value(&r).as_str().map(str::len), Some(601));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deeply_nested_data_is_a_range_error_not_a_crash() {
    let mut c = page_with_budget(60_000).await;
    let name_of = |body: &str| format!("(()=>{{try{{{body};return 'no error'}}catch(e){{return e.name}}}})()");
    for (what, body) in [
        ("JSON.parse of arrays 100,000 deep", "JSON.parse('['.repeat(100000)+']'.repeat(100000))"),
        ("JSON.parse of objects 100,000 deep", "JSON.parse('{\"a\":'.repeat(100000)+'1'+'}'.repeat(100000))"),
        ("JSON.stringify 100,000 deep", "let a=[];for(let i=0;i<100000;i++){a=[a]}JSON.stringify(a)"),
        ("toString of arrays 100,000 deep", "let a=[];for(let i=0;i<100000;i++){a=[a]}String(a)"),
        ("flat(Infinity) 100,000 deep", "let a=[];for(let i=0;i<100000;i++){a=[a]}a.flat(Infinity)"),
        ("structuredClone 100,000 deep", "let a=[];for(let i=0;i<100000;i++){a=[a]}structuredClone(a)"),
        ("flat(Infinity) of a cycle", "let a=[1];a.push(a);a.flat(Infinity)"),
    ] {
        let r = evaluate(&mut c, &name_of(body)).await;
        assert_eq!(value(&r), json!("RangeError"), "{what}");
    }
    // data nested as deep as real data goes is fine
    let r = evaluate(&mut c, "JSON.stringify(JSON.parse('['.repeat(1000)+']'.repeat(1000))).length").await;
    assert_eq!(value(&r), json!(2000));
    let r = evaluate(&mut c, "[1,[2,[3,[4,[5]]]]].flat(Infinity).join()").await;
    assert_eq!(value(&r), json!("1,2,3,4,5"));
    let r = evaluate(&mut c, "[1,[2,[3]]].flat().length").await;
    assert_eq!(value(&r), json!(3));
    // a cycle joins as nothing, as in Chrome
    let r = evaluate(&mut c, "(()=>{const a=[1,2];a.push(a);return String(a)})()").await;
    assert_eq!(value(&r), json!("1,2,"));
    // the page still works after all of it
    let r = evaluate(&mut c, "1+1").await;
    assert_eq!(value(&r), json!(2));
}

/// A structure a million levels deep that the page then drops: freeing it must not recurse on the native stack.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_a_million_deep_structure_does_not_overflow() {
    let mut c = page_with_budget(120_000).await;
    let r = evaluate(&mut c, "globalThis.deep=[];for(let i=0;i<1000000;i++){deep=[deep]};deep.length").await;
    assert_eq!(value(&r), json!(1));
    let r = evaluate(&mut c, "globalThis.deep=null;1").await;
    assert_eq!(value(&r), json!(1));
    let r = evaluate(&mut c, "'alive'").await;
    assert_eq!(value(&r), json!("alive"));
}

/// The same structure, still held by the page when the page is closed: the world is freed on a server thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_a_page_that_holds_a_million_deep_structure_does_not_overflow() {
    let mut c = page_with_budget(120_000).await;
    let r = evaluate(&mut c, "globalThis.deep=[];for(let i=0;i<1000000;i++){deep=[deep]};deep.length").await;
    assert_eq!(value(&r), json!(1));
    let target = c.frame();
    c.call("Target.closeTarget", json!({"targetId": target})).await.expect("close");
    c.settle(300).await;
    // the server is still there: a new page works
    let t = c.call("Target.createTarget", json!({"url": "about:blank"})).await.expect("createTarget");
    assert!(t["targetId"].is_string());
}

/// Closures that capture each other, a hundred thousand links long, freed when the page closes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_a_page_that_holds_a_long_closure_chain_does_not_overflow() {
    let mut c = page_with_budget(120_000).await;
    let r = evaluate(&mut c, "globalThis.chain=()=>0;for(let i=0;i<200000;i++){let prev=chain;chain=()=>prev};typeof chain").await;
    assert_eq!(value(&r), json!("function"));
    let target = c.frame();
    c.call("Target.closeTarget", json!({"targetId": target})).await.expect("close");
    c.settle(300).await;
    let t = c.call("Target.createTarget", json!({"url": "about:blank"})).await.expect("createTarget");
    assert!(t["targetId"].is_string());
}

/// Prints how deep each shape of recursion gets before the stack guard stops it, with `MAX_CALL_DEPTH` lifted (edit the
/// constant in `eval.rs` to run this): the native stack bytes per JavaScript call level are `STACK / depth`.
/// `cargo test --test interp_limits measure_stack_cost -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "measurement: needs MAX_CALL_DEPTH lifted"]
async fn measure_stack_cost() {
    let mut c = page_with_budget(0).await;
    for (shape, code) in [
        ("plain function f(){f()}", "let d=0;function f(){d++;f()}try{f()}catch(e){}return d"),
        ("arrow with an argument", "let d=0;const f=(n)=>{d++;return f(n+1)+1};try{f(0)}catch(e){}return d"),
        ("method call this.m()", "let d=0;const o={m(){d++;return this.m()}};try{o.m()}catch(e){}return d"),
        ("through [1].map(cb)", "let d=0;function h(){d++;return [1].map(h)}try{h()}catch(e){}return d"),
        ("through new C()", "let d=0;function C(){d++;new C()}try{new C()}catch(e){}return d"),
    ] {
        let expr = format!("(()=>{{{code}}})()");
        let r = evaluate(&mut c, &expr).await;
        let depth = r["result"]["value"].as_f64().unwrap_or(0.0);
        let stack = (512u64 << 20) as f64;
        eprintln!("STACK {shape:<28} depth {depth:>9.0}  ~{:>7.0} bytes per level", stack / depth.max(1.0));
    }
}

/// A script that runs out of its budget does not take the document's later events with it: the next entries start
/// fresh budgets, so a load listener registered by an earlier script still runs, and the timers after an endless one do.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_aborted_script_does_not_stop_the_load_event_or_later_timers() {
    let html = "<!doctype html><html><body><script>window.addEventListener('load',()=>{window.loaded=1});\
                setTimeout(()=>{for(;;){}},0);setTimeout(()=>{window.second=1},1);document.title='first'</script>\
                <script>for(;;){}</script><script>window.third=1</script></body></html>";
    let fx = fixture(vec![("/p", "text/html", html.to_string())]);
    let mut c = page_with_budget(300).await;
    c.page("Page.enable", json!({})).await.expect("enable");
    c.page("Page.navigate", json!({"url": fx.url("/p")})).await.expect("navigate");
    // let the timers come due, one budget at a time
    for _ in 0..40 {
        let r = evaluate(&mut c, "window.second===1").await;
        if r["result"]["value"] == json!(true) {
            break;
        }
        c.settle(100).await;
    }
    for (what, expr) in [("load listener", "window.loaded"), ("script after the endless one", "window.third"), ("timer after the endless timer", "window.second")] {
        let r = evaluate(&mut c, expr).await;
        assert_eq!(value(&r), json!(1), "{what}: {r}");
    }
}
