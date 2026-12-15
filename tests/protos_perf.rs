//! Micro-benchmark for builtin method dispatch: 200k `arr.push(i)` plus 200k `str.charAt(0)` calls, run as ten
//! 20k chunks (one long evaluation drops the CDP connection). Prints the minimum of five timed measurements of the
//! whole 200k+200k workload, so a before/after comparison is possible on a shared machine.

mod common;
use common::*;
use serde_json::json;
use std::time::Instant;

const CHUNK: &str = "(()=>{const a=[];for(let i=0;i<20000;i++)a.push(i);const s='abc';let n=0;\
for(let i=0;i<20000;i++)n+=s.charAt(0).length;return a.length+n})()";

const BASELINE_MS: f64 = 21199.0;

async fn workload(c: &mut Cdp) {
    for _ in 0..10 {
        let v = c.eval_value(CHUNK).await;
        assert_eq!(v, json!(40000), "chunk result");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn builtin_method_dispatch_micro_benchmark() {
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Runtime.enable", json!({})).await.expect("enable");
    workload(&mut c).await; // warm-up
    let mut best = f64::MAX;
    for _ in 0..5 {
        let t = Instant::now();
        workload(&mut c).await;
        best = best.min(t.elapsed().as_secs_f64() * 1000.0);
    }
    println!("PROTOS_BENCH min_ms={best:.1}");
    // Baseline recorded before the prototype change on the development machine: 21199 ms (min of five).
    // A shared GitHub runner measured 28773 ms (1.36x) for the same workload, so the regression
    // factor is 2.0: it still catches a real regression, and the absolute guard catches a hang.
    assert!(
        best <= BASELINE_MS * 2.0,
        "dispatch regressed: {best:.0} ms vs baseline {BASELINE_MS:.0} ms"
    );
    assert!(best < 120_000.0, "workload took {best:.0} ms");
}
