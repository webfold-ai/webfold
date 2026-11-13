//! Micro-benchmarks of the page interpreter. They are `#[ignore]`d (they take seconds and measure, they do not
//! assert speed); run them with
//!
//! ```text
//! cargo test --test interp_bench -- --ignored --nocapture
//! ```
//!
//! Every benchmark prints its wall time in milliseconds and checks its result, so a faster but wrong interpreter fails.
//! The script runs through `Runtime.evaluate` on a blank page; setup that is not being measured runs first, in a
//! separate evaluation.

mod common;
use common::*;
use serde_json::json;

struct Bench {
    name: &'static str,
    setup: &'static str,
    run: &'static str,
    expect: f64,
}

const BENCHES: &[Bench] = &[
    Bench {
        name: "a: for loop, s+=i, 1e6",
        setup: "",
        run: "(()=>{let s=0;for(let i=0;i<1e6;i++){s+=i}return s})()",
        expect: 499_999_500_000.0,
    },
    Bench {
        name: "b: loop calling f(i), 1e6",
        setup: "",
        run: "(()=>{function f(x){return x+1}let s=0;for(let i=0;i<1e6;i++){s+=f(i)}return s})()",
        expect: 500_000_500_000.0,
    },
    Bench {
        name: "c: array push and index, 1e6",
        setup: "",
        run: "(()=>{const a=[];for(let i=0;i<N;i++){a.push(i)}let s=0;for(let i=0;i<N;i++){s+=a[i]}return s})()",
        expect: 499_999_500_000.0,
    },
    Bench {
        name: "d: string concat, 100k",
        setup: "",
        run: "(()=>{let s='';for(let i=0;i<100000;i++){s+='x'}return s.length})()",
        expect: 100_000.0,
    },
    Bench {
        name: "e: object property get and set, 1e6",
        setup: "",
        run: "(()=>{const o={a:1,b:2};let s=0;for(let i=0;i<1e6;i++){o.a=i;s+=o.b}return s})()",
        expect: 2_000_000.0,
    },
    Bench {
        name: "f: recursive fib(25)",
        setup: "",
        run: "(()=>{function fib(n){return n<2?n:fib(n-1)+fib(n-2)}return fib(25)})()",
        expect: 75_025.0,
    },
    Bench {
        name: "h: closure reads three outer variables, 1e6",
        setup: "",
        run: "(()=>{let a=1,b=2,c=3;function f(){return a+b+c}let s=0;for(let i=0;i<1e6;i++){s+=f()}return s})()",
        expect: 6_000_000.0,
    },
    Bench {
        name: "i: loop over global variables, 1e6",
        setup: "",
        run: "var G=0;for(var gi=0;gi<1e6;gi++){G+=gi}G",
        expect: 499_999_500_000.0,
    },
    Bench {
        name: "j: twelve locals in a hot function, 1e6",
        setup: "",
        run: "(()=>{function f(x){let a=x,b=a+1,c=b+1,d=c+1,e=d+1,g=e+1,h=g+1,k=h+1,m=k+1,n=m+1,p=n+1,q=p+1;return q-x}let s=0;for(let i=0;i<1e6;i++){s+=f(i)}return s})()",
        expect: 11_000_000.0,
    },
    Bench {
        name: "k: Map of 200k whole-number keys, set and get",
        setup: "",
        run: "(()=>{const m=new Map();for(let i=0;i<200000;i++){m.set(i,i)}let s=0;for(let i=0;i<200000;i++){s+=m.get(i)}return s})()",
        expect: 19_999_900_000.0,
    },
    Bench {
        name: "g: arr.reduce over 500k",
        setup: "globalThis.big=new Array(500000).fill(1);big.length",
        run: "big.reduce((a,x)=>a+x,0)",
        expect: 500_000.0,
    },
];

/// CPU time of this process in milliseconds: it does not grow when the machine is busy with other work, as wall time does.
fn cpu_ms() -> f64 {
    #[repr(C)]
    struct Timespec {
        sec: i64,
        nsec: i64,
    }
    extern "C" {
        fn clock_gettime(clock: i32, ts: *mut Timespec) -> i32;
    }
    const CLOCK_PROCESS_CPUTIME_ID: i32 = 2;
    let mut ts = Timespec { sec: 0, nsec: 0 };
    // SAFETY: `ts` is a valid `timespec` for the call to fill.
    unsafe { clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
    ts.sec as f64 * 1000.0 + ts.nsec as f64 / 1e6
}

async fn evaluate(c: &mut Cdp, expr: &str) -> serde_json::Value {
    let r = c
        .page("Runtime.evaluate", json!({"expression": expr, "returnByValue": true}))
        .await
        .expect("evaluate");
    assert!(r.get("exceptionDetails").is_none(), "{expr}: {r}");
    r["result"]["value"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "benchmark: prints milliseconds"]
async fn interpreter_micro_benchmarks() {
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Runtime.enable", json!({})).await.expect("enable");
    // warm up: the first evaluation builds the page's world
    evaluate(&mut c, "1+1").await;
    let only = std::env::var("BENCH_ONLY").ok();
    eprintln!("---- interpreter benchmarks (ms, wall) ----");
    for b in BENCHES {
        if only.as_deref().is_some_and(|o| !b.name.starts_with(o)) {
            continue;
        }
        if !b.setup.is_empty() {
            evaluate(&mut c, b.setup).await;
        }
        // `N` in a script is the element count of the array benchmark: 1e6, or `BENCH_N` for a run on slow code
        let n: u64 = std::env::var("BENCH_N").ok().and_then(|v| v.parse().ok()).unwrap_or(1_000_000);
        let run = b.run.replace('N', &n.to_string());
        let expect = if b.name.starts_with("c:") { (n * (n - 1) / 2) as f64 } else { b.expect };
        let (start, cpu_start) = (std::time::Instant::now(), cpu_ms());
        let v = evaluate(&mut c, &run).await;
        let (ms, cpu) = (start.elapsed().as_secs_f64() * 1000.0, cpu_ms() - cpu_start);
        assert_eq!(v.as_f64(), Some(expect), "{}: {v}", b.name);
        eprintln!("BENCH {:<42} {:>9.1} cpu-ms {:>9.1} wall-ms{}", b.name, cpu, ms, if b.name.starts_with("c:") { format!("  (n = {n})") } else { String::new() });
    }
}
