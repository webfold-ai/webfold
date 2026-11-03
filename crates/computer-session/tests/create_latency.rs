#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Cold create of a process-tier Computer (Xvfb child): a regression guard with a generous
//! threshold and (ignored) a longer measurement. See `computer-oci/tests/create_latency.rs`.

use computer_display::Rect;
use computer_session::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Ceiling for the median of create + first frame, in milliseconds. A quiet 4 vCPU machine needs
/// about 75 ms (release) to 130 ms (debug); 1500 ms means an accident, not noise.
const CEILING_MS: f64 = 1500.0;

fn env_f64(k: &str) -> Option<f64> {
    std::env::var(k).ok().and_then(|v| v.parse().ok())
}

fn measure(runs: usize) -> Vec<(f64, f64)> {
    let base = tempfile::tempdir().unwrap();
    let backend = LocalXvfbBackend::new(LocalConfig::new(base.path().join("sessions"))).unwrap();
    let spec = ComputerSpec::default();
    let mut out = Vec::new();
    for i in 0..runs + 2 {
        let id = ComputerId::random().unwrap();
        let t = Instant::now();
        let mut inst = backend.create(&id, &spec).unwrap();
        let create = t.elapsed();
        let f = Instant::now();
        let mut src = inst.frame_source().unwrap();
        let (w, h) = src.size().unwrap();
        let px = src.grab(Rect { x: 0, y: 0, w, h }).unwrap();
        assert_eq!(px.len(), usize::from(w) * usize::from(h) * 4);
        let frame = f.elapsed();
        inst.destroy();
        if i >= 2 {
            let ms = |d: Duration| d.as_secs_f64() * 1000.0;
            out.push((ms(create), ms(frame)));
        }
    }
    out
}

fn stat(mut v: Vec<f64>) -> (f64, f64, f64) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| v[(((v.len() - 1) as f64) * q).round() as usize];
    (at(0.5), at(0.9), v[v.len() - 1])
}

fn report(s: &[(f64, f64)]) -> f64 {
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "TIER process ({profile}, n={}, load {})",
        s.len(),
        load.trim()
    );
    let rows: [(&str, Vec<f64>); 3] = [
        ("create", s.iter().map(|x| x.0).collect()),
        ("first_frame", s.iter().map(|x| x.1).collect()),
        ("create+frame", s.iter().map(|x| x.0 + x.1).collect()),
    ];
    let mut med = 0.0;
    for (n, v) in rows {
        let (m, p, x) = stat(v);
        println!("  {n:<14} median {m:8.2}  p90 {p:8.2}  max {x:8.2}  ms");
        med = m;
    }
    med
}

#[test]
fn cold_create_has_not_regressed_badly() {
    let runs = env_f64("COMPUTER_CREATE_RUNS").map_or(12, |v| v as usize);
    let ceiling = env_f64("COMPUTER_CREATE_MAX_MS").unwrap_or(CEILING_MS);
    let median = report(&measure(runs));
    assert!(
        median < ceiling,
        "median create+frame {median:.0} ms is over the {ceiling} ms ceiling; \
         see docs/desktop/computers/latency-create.md for what it should be"
    );
}

#[test]
#[ignore = "a measurement, not a test"]
fn profile() {
    let runs = env_f64("COMPUTER_CREATE_RUNS").map_or(50, |v| v as usize);
    report(&measure(runs));
}

/// Claims from a warm pool of real Xvfb desktops: `(claim, claim + first frame)` in ms.
fn measure_warm(runs: usize) -> Vec<(f64, f64)> {
    let base = tempfile::tempdir().unwrap();
    let backend = LocalXvfbBackend::new(LocalConfig::new(base.path().join("sessions"))).unwrap();
    let mgr = ComputerManager::new(
        Arc::new(backend),
        ManagerLimits {
            max_total: 8,
            max_per_tenant: 8,
        },
    )
    .with_pool(PoolConfig::new(Duration::from_secs(600)).class(ComputerSpec::default(), 2))
    .unwrap();
    let tenant = TenantId::new("bench").unwrap();
    let spec = ComputerSpec::default();
    let mut out = Vec::new();
    for i in 0..runs + 2 {
        let end = Instant::now() + Duration::from_secs(30);
        while mgr.pool_stats().unwrap().ready == 0 {
            assert!(Instant::now() < end, "the pool never filled");
            std::thread::sleep(Duration::from_millis(5));
        }
        let t = Instant::now();
        let c = mgr.create(&tenant, &spec, None).unwrap();
        let claim = t.elapsed();
        let mut src = c.frame_source().unwrap();
        let (w, h) = src.size().unwrap();
        src.grab(Rect { x: 0, y: 0, w, h }).unwrap();
        let both = t.elapsed();
        assert!(mgr.pool_origin(c.id()).is_some(), "served from the pool");
        mgr.destroy(&tenant, c.id(), "bench").unwrap();
        if i >= 2 {
            let ms = |d: Duration| d.as_secs_f64() * 1000.0;
            out.push((ms(claim), ms(both)));
        }
    }
    mgr.close_all("bench");
    out
}

fn report_warm(s: &[(f64, f64)]) -> f64 {
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "TIER process WARM ({profile}, n={}, load {})",
        s.len(),
        load.trim()
    );
    let mut med = 0.0;
    for (n, v) in [
        ("claim", s.iter().map(|x| x.0).collect::<Vec<_>>()),
        ("claim+frame", s.iter().map(|x| x.1).collect()),
    ] {
        let (m, p, x) = stat(v);
        println!("  {n:<14} median {m:8.2}  p90 {p:8.2}  max {x:8.2}  ms");
        if n == "claim" {
            med = m;
        }
    }
    med
}

/// A warm claim costs a pop, an X round trip or three and (here, no audit) nothing else: a few
/// milliseconds. 250 ms means it started building a desktop again.
const WARM_CEILING_MS: f64 = 250.0;

#[test]
fn a_warm_claim_has_not_regressed_badly() {
    let runs = env_f64("COMPUTER_CREATE_RUNS").map_or(10, |v| v as usize);
    let ceiling = env_f64("COMPUTER_WARM_MAX_MS").unwrap_or(WARM_CEILING_MS);
    let median = report_warm(&measure_warm(runs));
    assert!(
        median < ceiling,
        "median warm claim {median:.1} ms is over the {ceiling} ms ceiling; \
         see docs/desktop/computers/latency-create.md"
    );
}

#[test]
#[ignore = "a measurement, not a test"]
fn profile_warm() {
    let runs = env_f64("COMPUTER_CREATE_RUNS").map_or(50, |v| v as usize);
    report_warm(&measure_warm(runs));
}
