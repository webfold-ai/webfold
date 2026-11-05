#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Create-to-first-frame through the whole gateway, cold and warm, with the real (fsynced,
//! anchored) audit on: `POST /v1/computers`, mint a view token, open the WebSocket, finish the RFB
//! handshake, receive the first framebuffer update. One test is a regression guard with generous
//! thresholds; the other (ignored) prints the table for `docs/desktop/computers/latency-create.md`.

mod support;

use computer_gateway::config::WarmPoolConfig;
use serde_json::json;
use std::time::{Duration, Instant};
use support::*;

struct Run {
    post: Duration,
    first_frame: Duration,
}

async fn one(f: &Fixture) -> Run {
    let t0 = Instant::now();
    let (status, v) = f.create(json!({})).await;
    let post = t0.elapsed();
    assert_eq!(status, 201, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    let view = f.mint(&id, "view", 600).await;
    let (mut c, _close) = rfb_client(ws_ok(f, &id, &view).await).await;
    c.set_encodings(&[16, 0, -223]).await.unwrap();
    let (w, h) = (c.width, c.height);
    c.request(false, computer_display::Rect::full(w, h))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(15), c.read_update())
        .await
        .expect("a first frame")
        .unwrap();
    let first_frame = t0.elapsed();
    let r = http(
        f.addr,
        "DELETE",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    Run { post, first_frame }
}

fn stat(v: &mut [f64]) -> (f64, f64, f64) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| v[(((v.len() - 1) as f64) * q).round() as usize];
    (at(0.5), at(0.9), v[v.len() - 1])
}

fn print(label: &str, runs: &[Run]) -> (f64, f64) {
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "GATEWAY {label} ({profile}, n={}, load {})",
        runs.len(),
        load.trim()
    );
    let mut posts: Vec<f64> = runs.iter().map(|r| ms(r.post)).collect();
    let mut firsts: Vec<f64> = runs.iter().map(|r| ms(r.first_frame)).collect();
    let (pm, pp, px) = stat(&mut posts);
    let (fm, fp, fx) = stat(&mut firsts);
    println!("  POST /v1/computers   median {pm:8.2}  p90 {pp:8.2}  max {px:8.2}  ms");
    println!("  create->first frame  median {fm:8.2}  p90 {fp:8.2}  max {fx:8.2}  ms");
    (pm, fm)
}

async fn measure(warm: bool, runs: usize) -> Vec<Run> {
    let f = Fixture::start_audited(|c| {
        c.max_computers = 8;
        c.max_computers_per_tenant = 8;
        if warm {
            c.warm_pool = Some(WarmPoolConfig {
                size: 2,
                max_idle_secs: 600,
            });
        }
    })
    .await;
    let mut out = Vec::new();
    for i in 0..runs + 2 {
        if warm {
            let end = Instant::now() + Duration::from_secs(30);
            while f.mgr.pool_stats().unwrap().ready == 0 {
                assert!(Instant::now() < end, "the pool never filled");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
        let r = one(&f).await;
        if i >= 2 {
            out.push(r);
        }
    }
    if warm {
        assert!(f.mgr.pool_stats().unwrap().claimed >= runs as u64);
    }
    out
}

fn runs_from_env(default: usize) -> usize {
    std::env::var("COMPUTER_CREATE_RUNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Generous: a quiet machine needs well under half of these. They exist to catch "the pool stopped
/// working" or "create got several times slower", not drift. The first frame includes the whole
/// WebSocket and RFB path, which dominates in a debug build, so the warm ceiling is the same as the
/// cold one; the pool's effect is checked on the POST, where it is large and stable.
const COLD_CEILING_MS: f64 = 2500.0;
const WARM_CEILING_MS: f64 = 2500.0;

#[tokio::test]
async fn warm_create_to_first_frame_has_not_regressed_badly() {
    let n = runs_from_env(8);
    let cold = measure(false, n).await;
    let warm = measure(true, n).await;
    let (cold_post, cold_first) = print("COLD", &cold);
    let (warm_post, warm_first) = print("WARM", &warm);
    assert!(
        cold_first < COLD_CEILING_MS,
        "cold create->first frame median {cold_first:.0} ms is over {COLD_CEILING_MS} ms"
    );
    assert!(
        warm_first < WARM_CEILING_MS,
        "warm create->first frame median {warm_first:.0} ms is over {WARM_CEILING_MS} ms"
    );
    assert!(
        warm_post < cold_post,
        "a warm POST ({warm_post:.0} ms) must be faster than a cold one ({cold_post:.0} ms): \
         the pool is not serving claims"
    );
    assert!(warm_post < 500.0, "warm POST median {warm_post:.0} ms");
}

#[tokio::test]
#[ignore = "a measurement, not a test"]
async fn profile() {
    let n = runs_from_env(50);
    print("COLD", &measure(false, n).await);
    print("WARM", &measure(true, n).await);
}
