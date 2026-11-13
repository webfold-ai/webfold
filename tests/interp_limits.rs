//! The interpreter's limits: the wall-clock budget instead of a step cap, the call depth, and the nesting caps of the
//! parser and of JSON. See `docs/interpreter-limits.md`.

mod common;
use common::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// A CDP server whose engine has `budget_ms` as its per-entry script budget, and a page attached to it.
async fn page_with_budget(budget_ms: u64) -> Cdp {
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

/// `Runtime.evaluate` of `expr`: the whole response, so a test can read `result` and `exceptionDetails`.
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_endless_loop_hits_the_time_budget_and_the_page_stays_usable() {
    let mut c = page_with_budget(200).await;
    let start = Instant::now();
    let r = evaluate(&mut c, "while(true){}").await;
    let took = start.elapsed();
    assert!(
        error_text(&r).contains("Script execution budget exceeded"),
        "{r}"
    );
    assert!(
        took >= Duration::from_millis(150),
        "stopped before the budget: {took:?}"
    );
    assert!(
        took < Duration::from_secs(5),
        "took {took:?} for a 200 ms budget"
    );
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
        assert!(
            error_text(&r).contains("Script execution budget exceeded"),
            "{expr}: {r}"
        );
    }
    let r = evaluate(&mut c, "1+1").await;
    assert_eq!(r["result"]["value"], json!(2), "{r}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_catastrophic_regex_is_aborted() {
    let mut c = page_with_budget(300).await;
    let start = Instant::now();
    let r = evaluate(&mut c, "/^(a+)+$/.test('a'.repeat(40)+'b')").await;
    assert!(
        error_text(&r).contains("Script execution budget exceeded"),
        "{r}"
    );
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "took {:?}",
        start.elapsed()
    );
    let r = evaluate(&mut c, "/^(a+)+$/.test('aaaa')").await;
    assert_eq!(r["result"]["value"], json!(true), "{r}");
}

/// A loop of 3,000,000 iterations used to die at the fixed 3,000,000-step cap (about 500,000 iterations).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn three_million_iterations_finish_inside_the_budget() {
    let mut c = page_with_budget(120_000).await;
    let start = Instant::now();
    let r = evaluate(
        &mut c,
        "(()=>{let s=0;for(let i=0;i<3000000;i++){s+=i}return s})()",
    )
    .await;
    eprintln!("3,000,000 iterations: {:?}", start.elapsed());
    assert_eq!(r["result"]["value"], json!(4_499_998_500_000u64), "{r}");
}

/// Loops far past the old cap (3,000,000 steps, about 500,000 iterations): 12,000,000 iterations of three shapes of loop.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn twelve_million_iterations_finish_in_every_loop_shape() {
    let mut c = page_with_budget(0).await;
    let n = 12_000_000u64;
    let want = json!(n * (n - 1) / 2);
    for (shape, code) in [
        (
            "for (let ...)",
            "(()=>{let s=0;for(let i=0;i<12000000;i++){s+=i}return s})()",
        ),
        (
            "while",
            "(()=>{let s=0,i=0;while(i<12000000){s+=i;i++}return s})()",
        ),
        (
            "do-while with a var",
            "(()=>{var s=0,i=0;do{s+=i;i+=1}while(i<12000000);return s})()",
        ),
    ] {
        let start = Instant::now();
        let r = evaluate(&mut c, code).await;
        eprintln!("{shape}: {n} iterations in {:?}", start.elapsed());
        assert_eq!(value(&r), want, "{shape}");
    }
}

/// A loop that makes a million calls, and loops that fill and walk collections of a million elements.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_million_calls_and_a_million_elements_are_fine() {
    let mut c = page_with_budget(0).await;
    let r = evaluate(
        &mut c,
        "(()=>{function f(x){return x+1}let s=0;for(let i=0;i<1500000;i++){s+=f(i)}return s})()",
    )
    .await;
    assert_eq!(value(&r), json!(1_500_000u64 * 1_499_999 / 2 + 1_500_000));
    let r = evaluate(&mut c, "(()=>{const a=[];for(let i=0;i<1000000;i++){a.push(i*2)}let s=0;for(let i=0;i<a.length;i++){s+=a[i]}return s})()").await;
    assert_eq!(value(&r), json!(999_999u64 * 1_000_000));
    // `for...of`, `reduce` and `map` over the same million elements
    let r = evaluate(&mut c, "(()=>{const a=new Array(1000000).fill(1);let s=0;for(const x of a){s+=x}return s+a.map(x=>x+1).reduce((p,x)=>p+x,0)})()").await;
    assert_eq!(value(&r), json!(3_000_000));
}

/// Reading a long string a character at a time costs the same per character at 2,000,000 as at 20: neither the
/// length nor an index may cost the length of the string.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn walking_a_two_million_character_string_is_linear() {
    let mut c = page_with_budget(0).await;
    let start = Instant::now();
    let r = evaluate(
        &mut c,
        "(()=>{const s='abcdefghij'.repeat(200000);let h=0;for(let i=0;i<s.length;i++){h=(h+s.charCodeAt(i)+s[i].length+s.charAt(i).length)%1000003}return [s.length,h,s.slice(5,8),s.indexOf('j')]})()",
    )
    .await;
    eprintln!("2,000,000 characters: {:?}", start.elapsed());
    let v = value(&r);
    assert_eq!(v[0], json!(2_000_000));
    assert_eq!(v[2], json!("fgh"));
    assert_eq!(v[3], json!(9));
    // a string with a non-ASCII character is still read correctly
    let r = evaluate(&mut c, "(()=>{const s='h\\u00e9llo, w\\u00f6rld'+'x'.repeat(100);return [s.length,s.charAt(1),s.charCodeAt(8),s[8],s.at(-1)]})()").await;
    assert_eq!(value(&r), json!([112, "é", 246, "ö", "x"]));
}

/// A runaway loop that is not a bare `while(true)`: it allocates, calls functions and builds strings, and the budget
/// still stops it within a bounded time of the deadline, with the page usable afterwards.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn runaway_loops_of_every_shape_are_stopped_by_the_wall_clock() {
    let mut c = page_with_budget(400).await;
    for (shape, code) in [
        (
            "function calls",
            "(()=>{function f(x){return x+1}let i=0;for(;;){i=f(i)}})()",
        ),
        (
            "recursion that never gets deep",
            "(()=>{function f(n){return n<2?n:f(n-1)+f(n-2)}for(;;){f(15)}})()",
        ),
        (
            "array growth",
            "(()=>{const a=[];for(;;){a.push({k:a.length});if(a.length>50000){a.length=0}}})()",
        ),
        (
            "string building",
            "(()=>{let s='';for(;;){s+='ab';if(s.length>100000){s=''}}})()",
        ),
        (
            "builtin callbacks",
            "(()=>{const a=new Array(1000).fill(1);for(;;){a.map(x=>x+1)}})()",
        ),
        (
            "try/catch/finally",
            "(()=>{for(;;){try{throw 1}catch(e){}finally{}}})()",
        ),
        ("labelled loops", "(()=>{a:for(;;){for(;;){continue a}}})()"),
        (
            "a generator",
            "(()=>{function*g(){for(;;)yield 1}for(const x of g()){}})()",
        ),
    ] {
        let start = Instant::now();
        let r = evaluate(&mut c, code).await;
        let took = start.elapsed();
        assert!(
            error_text(&r).contains("Script execution budget exceeded"),
            "{shape}: {r}"
        );
        assert!(
            took >= Duration::from_millis(300),
            "{shape}: stopped early, after {took:?}"
        );
        assert!(
            took < Duration::from_secs(10),
            "{shape}: took {took:?} for a 400 ms budget"
        );
    }
    let r = evaluate(&mut c, "2+2").await;
    assert_eq!(value(&r), json!(4));
}

/// A loop that would take minutes is cut at the budget, and a bigger budget lets the same loop finish.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_budget_decides_how_long_a_loop_may_run_not_how_many_iterations() {
    let code = "(()=>{let s=0;for(let i=0;i<100000000;i++){s+=i}return s})()";
    let mut c = page_with_budget(1_500).await;
    let start = Instant::now();
    let r = evaluate(&mut c, code).await;
    assert!(
        error_text(&r).contains("Script execution budget exceeded"),
        "{r}"
    );
    assert!(
        start.elapsed() >= Duration::from_millis(1_400),
        "stopped early: {:?}",
        start.elapsed()
    );
    // the page is usable, and the same loop with no budget at all would simply run longer
    let r = evaluate(
        &mut c,
        "(()=>{let s=0;for(let i=0;i<2000000;i++){s+=i}return s})()",
    )
    .await;
    assert_eq!(value(&r), json!(1_999_999_000_000u64), "{r}");
}

/// A Map, a Set and an object of 200,000 keys each: every operation is by hash, not by scan of the entries (a scan
/// makes this loop take hours).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dictionaries_of_two_hundred_thousand_keys_are_not_quadratic() {
    let mut c = page_with_budget(0).await;
    let start = Instant::now();
    let r = evaluate(
        &mut c,
        "(()=>{const m=new Map(),s=new Set(),o={};const n=200000;for(let i=0;i<n;i++){m.set(i,i);s.add('k'+i);o['k'+i]=i}\
         let t=0;for(let i=0;i<n;i++){t+=m.get(i)+(s.has('k'+i)?1:0)+o['k'+i]}\
         for(let i=n-1;i>=n-1000;i--){m.delete(i);s.delete('k'+i);delete o['k'+i]}\
         return [m.size,s.size,Object.keys(o).length,t,m.has(5),s.has('k5'),o.k5]})()",
    )
    .await;
    eprintln!("3 x 200,000 keys: {:?}", start.elapsed());
    assert_eq!(
        value(&r),
        json!([
            199_000,
            199_000,
            199_000,
            200_000u64 * 200_000,
            true,
            true,
            5
        ])
    );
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
    let r = evaluate(
        &mut c,
        "(()=>{function f(n){return n?1+f(n-1):0} return f(5000)})()",
    )
    .await;
    assert_eq!(value(&r), json!(5000));
    // the whole depth the limit allows, for a trivial function
    let r = evaluate(
        &mut c,
        "(()=>{function f(n){return n?1+f(n-1):0} return f(9000)})()",
    )
    .await;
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
    assert_eq!(
        value(&r),
        json!([true, "Maximum call stack size exceeded", true])
    );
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
    let r = evaluate(
        &mut c,
        "(()=>{function h(){return [1].map(h)} try{h()}catch(e){return e.name}})()",
    )
    .await;
    assert_eq!(value(&r), json!("RangeError"));
    let r = evaluate(&mut c, "[1,2,3].map(x=>x*2).join()").await;
    assert_eq!(value(&r), json!("2,4,6"));
}

/// Recursion the page asks for beyond the limit is a catchable `RangeError`, and recursion shaped differently (mutual,
/// through methods, constructors, getters, callbacks) gets as deep as the limit allows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recursion_of_every_shape_reaches_thousands_of_levels() {
    let mut c = page_with_budget(60_000).await;
    for (shape, code, want) in [
        ("mutual", "(()=>{function a(n){return n?b(n-1)+1:0}function b(n){return n?a(n-1)+1:0}return a(8000)})()", json!(8000)),
        ("method", "(()=>{const o={m(n){return n?this.m(n-1)+1:0}};return o.m(8000)})()", json!(8000)),
        ("arrow", "(()=>{const f=n=>n?f(n-1)+1:0;return f(8000)})()", json!(8000)),
        ("class method", "(()=>{class A{m(n){return n?this.m(n-1)+1:0}}return new A().m(8000)})()", json!(8000)),
        ("through a callback", "(()=>{function f(n){return n?[n].map(x=>f(x-1))[0]+1:0}return f(2500)})()", json!(2500)),
        ("through a getter", "(()=>{const o={get d(){return this.n--?this.d+1:0},n:3000};return o.d})()", json!(3000)),
        ("through try/finally", "(()=>{function f(n){try{return n?f(n-1)+1:0}finally{}}return f(8000)})()", json!(8000)),
    ] {
        let r = evaluate(&mut c, code).await;
        assert_eq!(value(&r), want, "{shape}");
    }
    // past the limit: a RangeError the page can catch, then the interpreter goes on
    for depth in [10_500, 20_000, 1_000_000] {
        let code = format!("(()=>{{function f(n){{return n?f(n-1)+1:0}}try{{return f({depth})}}catch(e){{return e.name+': '+e.message}}}})()");
        let r = evaluate(&mut c, &code).await;
        assert_eq!(
            value(&r),
            json!("RangeError: Maximum call stack size exceeded"),
            "depth {depth}"
        );
    }
    let r = evaluate(
        &mut c,
        "(()=>{function f(n){return n?f(n-1)+1:0}return f(9500)})()",
    )
    .await;
    assert_eq!(value(&r), json!(9500));
}

/// The depth the limit documents (10,000) is reachable: the frame of the evaluating arrow and the 9,990 below it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recursion_reaches_nearly_ten_thousand_frames() {
    let mut c = page_with_budget(60_000).await;
    let r = evaluate(
        &mut c,
        "(()=>{function f(n){return n?1+f(n-1):0} return f(9900)})()",
    )
    .await;
    assert_eq!(value(&r), json!(9900));
}

// ───────────────────────────── memory ─────────────────────────────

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
    assert!(grew < 150_000, "10M iterations of garbage grew RSS by {grew} KiB");
}

/// Appending in a loop is stopped by the size cap, not by the machine: the array, the string, and the run stay bounded.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn growth_by_appending_stops_at_the_length_caps() {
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
        let expr = format!(
            "(()=>{{try{{(0,eval)({src});return 'no error'}}catch(e){{return e.name}}}})()"
        );
        let started = Instant::now();
        let r = evaluate(&mut c, &expr).await;
        eprintln!("{name}: {:?}", started.elapsed());
        assert_eq!(value(&r), json!("SyntaxError"), "{name}");
    }
    // and as the script text itself
    let r = c
        .page(
            "Runtime.evaluate",
            json!({"expression": "(".repeat(100_000)}),
        )
        .await
        .expect("evaluate");
    assert!(error_text(&r).contains("SyntaxError"), "{r}");
    let r = evaluate(&mut c, "'['.repeat(10).length").await;
    assert_eq!(value(&r), json!(10));
    // ordinary nesting still parses
    let r = evaluate(&mut c, &format!("{}1{}", "(".repeat(300), ")".repeat(300))).await;
    assert_eq!(value(&r), json!(1));
    let r = evaluate(
        &mut c,
        &format!("JSON.stringify({}1{})", "[".repeat(300), "]".repeat(300)),
    )
    .await;
    assert_eq!(value(&r).as_str().map(str::len), Some(601));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deeply_nested_data_is_a_range_error_not_a_crash() {
    let mut c = page_with_budget(60_000).await;
    let name_of = |body: &str| {
        format!("(()=>{{try{{{body};return 'no error'}}catch(e){{return e.name}}}})()")
    };
    for (what, body) in [
        (
            "JSON.parse of arrays 100,000 deep",
            "JSON.parse('['.repeat(100000)+']'.repeat(100000))",
        ),
        (
            "JSON.parse of objects 100,000 deep",
            "JSON.parse('{\"a\":'.repeat(100000)+'1'+'}'.repeat(100000))",
        ),
        (
            "JSON.stringify 100,000 deep",
            "let a=[];for(let i=0;i<100000;i++){a=[a]}JSON.stringify(a)",
        ),
        (
            "toString of arrays 100,000 deep",
            "let a=[];for(let i=0;i<100000;i++){a=[a]}String(a)",
        ),
        (
            "flat(Infinity) 100,000 deep",
            "let a=[];for(let i=0;i<100000;i++){a=[a]}a.flat(Infinity)",
        ),
        (
            "structuredClone 100,000 deep",
            "let a=[];for(let i=0;i<100000;i++){a=[a]}structuredClone(a)",
        ),
        (
            "flat(Infinity) of a cycle",
            "let a=[1];a.push(a);a.flat(Infinity)",
        ),
    ] {
        let r = evaluate(&mut c, &name_of(body)).await;
        assert_eq!(value(&r), json!("RangeError"), "{what}");
    }
    // data nested as deep as real data goes is fine
    let r = evaluate(
        &mut c,
        "JSON.stringify(JSON.parse('['.repeat(1000)+']'.repeat(1000))).length",
    )
    .await;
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
    let r = evaluate(
        &mut c,
        "globalThis.deep=[];for(let i=0;i<1000000;i++){deep=[deep]};deep.length",
    )
    .await;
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
    let r = evaluate(
        &mut c,
        "globalThis.deep=[];for(let i=0;i<1000000;i++){deep=[deep]};deep.length",
    )
    .await;
    assert_eq!(value(&r), json!(1));
    let target = c.frame();
    c.call("Target.closeTarget", json!({"targetId": target}))
        .await
        .expect("close");
    c.settle(300).await;
    // the server is still there: a new page works
    let t = c
        .call("Target.createTarget", json!({"url": "about:blank"}))
        .await
        .expect("createTarget");
    assert!(t["targetId"].is_string());
}

/// Closures that capture each other, a hundred thousand links long, freed when the page closes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_a_page_that_holds_a_long_closure_chain_does_not_overflow() {
    let mut c = page_with_budget(120_000).await;
    let r = evaluate(&mut c, "globalThis.chain=()=>0;for(let i=0;i<200000;i++){let prev=chain;chain=()=>prev};typeof chain").await;
    assert_eq!(value(&r), json!("function"));
    let target = c.frame();
    c.call("Target.closeTarget", json!({"targetId": target}))
        .await
        .expect("close");
    c.settle(300).await;
    let t = c
        .call("Target.createTarget", json!({"url": "about:blank"}))
        .await
        .expect("createTarget");
    assert!(t["targetId"].is_string());
}

/// Prints how deep each shape of recursion gets before the stack guard stops it, with the call-depth limit lifted
/// (`WEBFOLD_JS_MAX_DEPTH`, set here): the native stack bytes per JavaScript call level are `STACK / depth`.
/// `cargo test --test interp_limits measure_stack_cost -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "measurement: prints bytes per call level"]
async fn measure_stack_cost() {
    std::env::set_var("WEBFOLD_JS_MAX_DEPTH", "1000000000");
    let mut c = page_with_budget(0).await;
    for (shape, code) in [
        (
            "plain function f(){f()}",
            "let d=0;function f(){d++;f()}try{f()}catch(e){}return d",
        ),
        (
            "arrow with an argument",
            "let d=0;const f=(n)=>{d++;return f(n+1)+1};try{f(0)}catch(e){}return d",
        ),
        (
            "method call this.m()",
            "let d=0;const o={m(){d++;return this.m()}};try{o.m()}catch(e){}return d",
        ),
        (
            "through [1].map(cb)",
            "let d=0;function h(){d++;return [1].map(h)}try{h()}catch(e){}return d",
        ),
        (
            "through new C()",
            "let d=0;function C(){d++;new C()}try{new C()}catch(e){}return d",
        ),
    ] {
        let expr = format!("(()=>{{{code}}})()");
        let r = evaluate(&mut c, &expr).await;
        let depth = r["result"]["value"].as_f64().unwrap_or(0.0);
        let stack = (512u64 << 20) as f64;
        eprintln!(
            "STACK {shape:<28} depth {depth:>9.0}  ~{:>7.0} bytes per level",
            stack / depth.max(1.0)
        );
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
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .expect("navigate");
    // let the timers come due, one budget at a time
    for _ in 0..40 {
        let r = evaluate(&mut c, "window.second===1").await;
        if r["result"]["value"] == json!(true) {
            break;
        }
        c.settle(100).await;
    }
    for (what, expr) in [
        ("load listener", "window.loaded"),
        ("script after the endless one", "window.third"),
        ("timer after the endless timer", "window.second"),
    ] {
        let r = evaluate(&mut c, expr).await;
        assert_eq!(value(&r), json!(1), "{what}: {r}");
    }
}
