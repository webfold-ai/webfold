#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Measured latency of the accessibility path against a live Computer. Prints a table (run with
//! `--nocapture`) and fails only on very generous bounds, so it detects a regression of an order of
//! magnitude and not noise.

mod common;
use atspi_perception::{actuate, ActionKind, Perception, Verify};
use common::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Generous: a measurement must not be a timeout test, and the host may be busy.
const SLOW: Duration = Duration::from_secs(30);

struct Stats {
    n: usize,
    min: Duration,
    median: Duration,
    p95: Duration,
    max: Duration,
}

fn stats(mut v: Vec<Duration>) -> Stats {
    v.sort();
    let n = v.len();
    Stats {
        n,
        min: v[0],
        median: v[n / 2],
        p95: v[((n * 95).div_ceil(100)).min(n) - 1],
        max: v[n - 1],
    }
}

fn row(label: &str, s: &Stats, extra: &str) {
    let ms = |d: Duration| format!("{:.2}", d.as_secs_f64() * 1000.0);
    eprintln!(
        "| {label:<58} | {:>3} | {:>8} | {:>8} | {:>8} | {:>8} | {extra} |",
        s.n,
        ms(s.min),
        ms(s.median),
        ms(s.p95),
        ms(s.max)
    );
}

fn count(n: &atspi_perception::UiNode) -> usize {
    1 + n.children.iter().map(count).sum::<usize>()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tree_snapshot_and_action_round_trip() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let _small = stack.start_app(&c, "small", 0);
    let c_big = stack.computer("acme");
    let _big = stack.start_app(&c_big, "big", 100);
    let c_huge = stack.computer("acme");
    let _huge = stack.start_app(&c_huge, "huge", 500);

    eprintln!(
        "\nprofile: {}",
        if cfg!(debug_assertions) {
            "dev (unoptimised)"
        } else {
            "release"
        }
    );
    eprintln!(
        "| {:<58} | {:>3} | {:>8} | {:>8} | {:>8} | {:>8} | nodes |",
        "operation (ms)", "n", "min", "median", "p95", "max"
    );

    for (label, comp, app, needle, big) in [
        ("tree snapshot, small app", &c, "small", "Volume", false),
        ("tree snapshot, 100-row list", &c_big, "big", "row 99", true),
        (
            "tree snapshot, 500-row list",
            &c_huge,
            "huge",
            "row 499",
            true,
        ),
    ] {
        let mut s = session_opts(comp, app, false, SLOW).await;
        observe_until(&mut s, Duration::from_secs(30), needle).await;

        // Raw tree walk (Perception::expand), depth 8, three ways: element by element as before this
        // work, concurrent without the bulk cache, and the default (concurrent + bulk cache).
        let mut nodes = 0;
        for (mode, perception) in [
            ("sequential, no cache (before)", {
                Perception::connect_address(&comp.a11y_address().unwrap(), SLOW)
                    .await
                    .unwrap()
                    .with_concurrency(1)
                    .with_cache(false)
            }),
            ("concurrent, no cache", {
                Perception::connect_address(&comp.a11y_address().unwrap(), SLOW)
                    .await
                    .unwrap()
                    .with_cache(false)
            }),
            ("concurrent + cache (default)", {
                Perception::connect_address(&comp.a11y_address().unwrap(), SLOW)
                    .await
                    .unwrap()
            }),
        ] {
            let entry = perception
                .applications()
                .await
                .unwrap()
                .into_iter()
                .find(|a| a.name == app)
                .unwrap();
            // The first walk of a cache-reading mode may find a toolkit's cache still filling; the
            // measured runs are the steady state an agent sees.
            perception.expand(&entry.handle, 8).await.unwrap();
            let mut times = Vec::new();
            for _ in 0..if big { 5 } else { 15 } {
                let t = Instant::now();
                let tree = perception.expand(&entry.handle, 8).await.unwrap();
                times.push(t.elapsed());
                nodes = count(&tree);
            }
            let st = stats(times);
            row(&format!("{label}: expand, {mode}"), &st, &nodes.to_string());
            if mode.starts_with("concurrent + cache") {
                assert!(st.median < Duration::from_secs(10), "{:?}", st.median);
            }
        }

        // Full observation: tree + interface probing + offers.
        let mut times = Vec::new();
        let mut offers = 0;
        for _ in 0..if big { 4 } else { 10 } {
            let t = Instant::now();
            let o = s.observe().await.unwrap();
            times.push(t.elapsed());
            offers = o.actions.len();
        }
        let st = stats(times);
        row(
            &format!("{label}: DesktopSession::observe (tree + offers)"),
            &st,
            &format!("{nodes} nodes, {offers} offers"),
        );
        assert!(st.median < Duration::from_secs(20), "{:?}", st.median);
    }

    // Actions on the small app.
    let p = Perception::connect_address(&c.a11y_address().unwrap(), SLOW)
        .await
        .unwrap();
    let entry = p
        .applications()
        .await
        .unwrap()
        .into_iter()
        .find(|a| a.name == "small")
        .unwrap();
    let tree = p.expand(&entry.handle, 8).await.unwrap();
    fn find(
        n: &atspi_perception::UiNode,
        role: &str,
        name: &str,
    ) -> Option<atspi_perception::UiNode> {
        if n.role == role && n.name == name {
            return Some(n.clone());
        }
        n.children.iter().find_map(|c| find(c, role, name))
    }
    let button = find(&tree, "button", "Press Me").unwrap();
    let node = p.resolve_for_action(&button.handle).await.unwrap();

    // The raw accessibility call: Action.do_action, nothing else.
    let mut times = Vec::new();
    for _ in 0..50 {
        let t = Instant::now();
        let r = actuate::perform(&p, &node.r#ref, ActionKind::Click, None, false)
            .await
            .unwrap();
        times.push(t.elapsed());
        assert!(matches!(r, actuate::Actuation::Done(_)));
    }
    let st = stats(times);
    row(
        "action: actuate::perform click (name scan + do_action)",
        &st,
        "",
    );
    assert!(st.median < Duration::from_secs(1), "{:?}", st.median);

    // The same through the session: identity, offer, scope, revalidation, effect, evidence,
    // re-observation. Ungated, then behind the takeover gate.
    for gated in [false, true] {
        let mut s = session_opts(&c, "small", false, SLOW).await;
        if gated {
            s = s.with_gate(Arc::new(c.agent_handle().unwrap()));
        }
        for verify in [Verify::None, Verify::Final] {
            let mut obs = observe_until(&mut s, Duration::from_secs(30), "Volume").await;
            let mut times = Vec::new();
            for _ in 0..20 {
                let mut req = request(&obs, ActionKind::Perform, "button", "Press Me", None);
                req.action.verify = verify;
                let t = Instant::now();
                let resp = s.act(&req, None).await.unwrap();
                times.push(t.elapsed());
                obs = resp.observation;
            }
            let st = stats(times);
            row(
                &format!(
                    "action: DesktopSession::act perform, {}, verify={verify:?}",
                    if gated { "gated" } else { "ungated" }
                ),
                &st,
                "includes re-observation",
            );
            assert!(st.median < Duration::from_secs(10), "{:?}", st.median);
        }
    }

    // The gate on its own: lock + arbiter + run + unlock around a no-op.
    let gate: Arc<dyn atspi_perception::ActGate> = Arc::new(c.agent_handle().unwrap());
    let mut times = Vec::new();
    for _ in 0..200 {
        let t = Instant::now();
        gate.permit_and_run(Box::pin(async {
            Ok(actuate::Performed {
                mechanism: "noop".into(),
                accepted: true,
                detail: serde_json::json!({}),
            })
        }))
        .await
        .unwrap();
        times.push(t.elapsed());
    }
    row(
        "gate only: ActGate::permit_and_run around a no-op",
        &stats(times),
        "",
    );
}
