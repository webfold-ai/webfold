#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The warm pool over real containers: a member is a running container nobody owns yet; a claim
//! gives it to a tenant with a fresh id; a touched member is destroyed; nothing is left behind.

mod support;

use computer_session::{ComputerManager, ManagerLimits, PoolConfig, TenantId};
use std::sync::Arc;
use std::time::Duration;
use support::*;

fn tenant() -> TenantId {
    TenantId::new("acme").unwrap()
}

fn wait_ready(mgr: &ComputerManager, n: usize) {
    wait_for("the pool to fill", || {
        let s = mgr.pool_stats().unwrap();
        if s.refill_failures > 0 {
            panic!("a member could not be created: {s:?} (see the log)");
        }
        s.ready >= n
    });
}

#[test]
fn a_claimed_container_is_fresh_for_its_tenant_and_a_touched_one_is_never_handed_out() {
    if !can_run("warm pool") {
        return;
    }
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, CreateWindowAux, WindowClass};
    let r = rig_with(|c| {
        c.limits.memory_bytes = 256 << 20;
        c.limits.pids = 256;
        c.limits.cpu_millis = 2000;
        c.limits.tmpfs_bytes = 16 << 20;
    });
    let mgr = ComputerManager::new(Arc::new(r.backend.clone()), ManagerLimits::default())
        .with_pool(PoolConfig::new(Duration::from_secs(600)).class(spec(), 2))
        .unwrap();
    wait_ready(&mgr, 2);
    assert_eq!(
        r.backend.runtime().list().unwrap().len(),
        2,
        "two running members"
    );
    assert_eq!(mgr.live(), 0);

    // A claim is served by a member that was already running.
    let t0 = std::time::Instant::now();
    let c = mgr.create(&tenant(), &spec(), None).unwrap();
    let took = t0.elapsed();
    eprintln!("claim took {took:?}");
    let internal = mgr.pool_origin(c.id()).expect("served from the pool");
    assert_ne!(&internal, c.id());
    assert!(
        took < Duration::from_millis(500),
        "a claim should not build a container: {took:?}"
    );
    assert!(c.usage().is_some() || !c.status().pids.is_empty());

    // The pool refills with a new container; the claimed one is no longer in it.
    wait_ready(&mgr, 2);
    let names = r.backend.runtime().list().unwrap();
    assert_eq!(names.len(), 3, "{names:?}");
    drop(c);

    // A claimed Computer's display is pristine at hand-over and not once anything touches it,
    // which is exactly what the claim check relies on to refuse a touched pool member.
    let c2 = mgr.create(&tenant(), &spec(), None).unwrap();
    let addr = c2.x11_addr().unwrap();
    computer_display::x11::assert_pristine(&addr).expect("freshly claimed is pristine");
    let (conn, screen) = addr.connect().unwrap();
    let root = conn.setup().roots[screen].root;
    let w = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        w,
        root,
        0,
        0,
        4,
        4,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new(),
    )
    .unwrap();
    conn.get_input_focus().unwrap().reply().unwrap();
    assert!(computer_display::x11::assert_pristine(&addr).is_err());

    // Tear down: nothing of any Computer or member survives.
    mgr.close_all("test_over");
    wait_for("the runtime to be empty", || {
        r.backend.runtime().list().unwrap().is_empty()
    });
    assert!(computer_oci::mounts_under(&r.base.path().canonicalize().unwrap()).is_empty());
}

/// A claim of a running container is a pop and a few X round trips. 250 ms would mean a container
/// is being built again.
const WARM_CEILING_MS: f64 = 250.0;

fn claims(runs: usize) -> Vec<f64> {
    let r = rig_with(|c| {
        c.limits.memory_bytes = 256 << 20;
        c.limits.pids = 256;
        c.limits.cpu_millis = 2000;
        c.limits.tmpfs_bytes = 16 << 20;
    });
    let mgr = ComputerManager::new(Arc::new(r.backend.clone()), ManagerLimits::default())
        .with_pool(PoolConfig::new(Duration::from_secs(600)).class(spec(), 2))
        .unwrap();
    let mut out = Vec::new();
    for i in 0..runs + 2 {
        wait_ready(&mgr, 1);
        let t = std::time::Instant::now();
        let c = mgr.create(&tenant(), &spec(), None).unwrap();
        let took = t.elapsed();
        assert!(mgr.pool_origin(c.id()).is_some());
        mgr.destroy(&tenant(), c.id(), "bench").unwrap();
        if i >= 2 {
            out.push(took.as_secs_f64() * 1000.0);
        }
    }
    mgr.close_all("bench");
    out
}

fn report_claims(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| v[(((v.len() - 1) as f64) * q).round() as usize];
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "TIER container WARM ({profile}, n={}, load {})\n  claim          median {:8.2}  p90 {:8.2}  max {:8.2}  ms",
        v.len(),
        load.trim(),
        at(0.5),
        at(0.9),
        v[v.len() - 1]
    );
    at(0.5)
}

#[test]
fn a_warm_container_claim_has_not_regressed_badly() {
    if !can_run("warm claim guard") {
        return;
    }
    let ceiling = std::env::var("COMPUTER_WARM_MAX_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(WARM_CEILING_MS);
    let median = report_claims(claims(10));
    assert!(
        median < ceiling,
        "median warm claim {median:.1} ms is over {ceiling} ms; see docs/desktop/computers/latency-create.md"
    );
}

#[test]
#[ignore = "a measurement, not a test"]
fn profile_warm() {
    if !can_run("warm profile") {
        return;
    }
    let runs = std::env::var("COMPUTER_CREATE_RUNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(50);
    report_claims(claims(runs));
}
