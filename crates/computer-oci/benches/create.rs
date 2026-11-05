#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Create-latency benchmark: how long from "create a Computer" to "a frame can be read", per tier
//! and per phase, over many runs.
//!
//! ```text
//! cargo bench -p computer-oci --bench create -- [--runs N] [--tiers oci,process] [--pool N]
//! ```
//!
//! * `--runs N`   runs per tier (default 50; 5 under `--test`, so `cargo test --benches` is quick)
//! * `--tiers`    comma list of `oci`, `process` (default both)
//! * `--pool`     also measure the warm-pool claim (pool of 2), with and without the audit
//! * `--check`    exit non-zero if the median regresses past the thresholds in
//!   `docs/desktop/computers/latency-create.md` (the CI guard)
//!
//! What a row means: `backend` is `OciBackend::create` / `LocalXvfbBackend::create` returning (the
//! display accepts an authenticated connection). `frame` is then taking the first full-screen
//! `GetImage`. `manager` is `ComputerManager::create` with a real, fsynced, anchored audit trail.
//! Everything is wall-clock, one Computer at a time, on whatever machine runs it; the load
//! average is printed so a noisy run can be recognised. Needs root, runc and Xvfb; prints why and
//! exits 0 when they are missing.

#[path = "../tests/support/mod.rs"]
mod support;

use computer_audit::{FileKeyProvider, DEFAULT_KEY_NAME};
use computer_display::Rect;
use computer_gateway::audit::GatewayAudit;
use computer_gateway::config::{AuditConfig, TamperPolicy};
use computer_oci::*;
use computer_session::{
    BackendError, ComputerBackend, ComputerId, ComputerManager, ComputerSpec, CreateTimings,
    Instance, LocalConfig, LocalXvfbBackend, ManagerLimits,
};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

#[derive(Default)]
struct Series(Vec<f64>);

impl Series {
    fn push(&mut self, d: Duration) {
        self.0.push(ms(d));
    }
    fn stat(&self) -> (f64, f64, f64, f64) {
        let mut v = self.0.clone();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        if v.is_empty() {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let at = |q: f64| v[(((v.len() - 1) as f64) * q).round() as usize];
        (v[0], at(0.5), at(0.9), v[v.len() - 1])
    }
}

fn print_table(title: &str, rows: &[(String, Series)]) {
    println!("\n{title}");
    println!(
        "  {:<22} {:>9} {:>9} {:>9} {:>9}",
        "phase", "min ms", "median", "p90", "max"
    );
    for (name, s) in rows {
        let (mn, md, p9, mx) = s.stat();
        println!("  {name:<22} {mn:>9.2} {md:>9.2} {p9:>9.2} {mx:>9.2}");
    }
}

fn loadavg() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn machine() {
    let cpu = std::fs::read_to_string("/proc/cpuinfo")
        .unwrap_or_default()
        .lines()
        .find(|l| l.starts_with("model name"))
        .map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string())
        .unwrap_or_default();
    let n = std::thread::available_parallelism().map_or(0, |n| n.get());
    let profile = if cfg!(debug_assertions) {
        "debug (unoptimised)"
    } else {
        "release"
    };
    println!("machine: {n} vCPU, {cpu}");
    println!("build of this benchmark and of computer-init: {profile}");
    println!("load average at start: {}", loadavg());
}

/// A backend that remembers how long each create took and, for the container tier, the phases.
struct Timed<B> {
    inner: B,
    phases: Mutex<Vec<CreateTimings>>,
    total: Mutex<Vec<Duration>>,
}

trait Phased {
    fn create_phased(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<(Box<dyn Instance>, Option<CreateTimings>), BackendError>;
}

impl<B: ComputerBackend> Phased for B {
    fn create_phased(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<(Box<dyn Instance>, Option<CreateTimings>), BackendError> {
        let i = self.create(id, spec)?;
        let t = i.create_timings();
        Ok((i, t))
    }
}

impl<B: Phased + Send + Sync + 'static> ComputerBackend for Timed<B> {
    fn name(&self) -> &'static str {
        "timed"
    }
    fn supports_pool(&self) -> bool {
        true
    }
    fn create(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        let t = Instant::now();
        let (i, ph) = self.inner.create_phased(id, spec)?;
        self.total.lock().unwrap().push(t.elapsed());
        if let Some(ph) = ph {
            self.phases.lock().unwrap().push(ph);
        }
        Ok(i)
    }
}

fn audit_for(base: &std::path::Path) -> Arc<GatewayAudit> {
    let key = base.join("keys/anchor.key");
    std::fs::create_dir_all(key.parent().unwrap()).unwrap();
    FileKeyProvider::create(&key, DEFAULT_KEY_NAME).unwrap();
    GatewayAudit::open(&AuditConfig {
        dir: base.join("audit"),
        anchor_dir: base.join("anchors"),
        key_file: Some(key),
        key_kleis: None,
        key_signer: None,
        trust_list: None,
        anchor_every_events: 64,
        anchor_interval_secs: 30,
        anchor_on_transition: true,
        fail_grace_secs: 60,
        on_tamper: TamperPolicy::Refuse,
        ship: None,
    })
    .unwrap()
}

/// Wall-clock of `AuditFactory::open` as the manager sees it.
struct TimedAudit {
    inner: Arc<dyn computer_session::AuditFactory>,
    open: Mutex<Vec<Duration>>,
}

impl computer_session::AuditFactory for TimedAudit {
    fn open(
        &self,
        c: &ComputerId,
        t: &computer_session::TenantId,
    ) -> Result<Box<dyn computer_takeover::AuditHook>, String> {
        let s = Instant::now();
        let r = self.inner.open(c, t);
        self.open.lock().unwrap().push(s.elapsed());
        r
    }
}

fn desktop_spec() -> ComputerSpec {
    // The gateway's default desktop.
    ComputerSpec::default()
}

struct TierResult {
    /// Median of `manager` (the whole create as a caller sees it) in ms.
    manager_median: f64,
    /// Median of the first-frame time after the manager returned.
    backend_median: f64,
}

fn run_tier<B: Phased + Send + Sync + 'static>(
    name: &str,
    backend: B,
    runs: usize,
    base: &std::path::Path,
    destroy_note: bool,
) -> TierResult {
    let timed = Arc::new(Timed {
        inner: backend,
        phases: Mutex::new(Vec::new()),
        total: Mutex::new(Vec::new()),
    });
    let audit = audit_for(base);
    let ta = Arc::new(TimedAudit {
        inner: audit.factory(),
        open: Mutex::new(Vec::new()),
    });
    let mgr = ComputerManager::new(
        timed.clone(),
        ManagerLimits {
            max_total: 8,
            max_per_tenant: 8,
        },
    )
    .with_audit(ta.clone());
    let tenant = computer_session::TenantId::new("bench").unwrap();
    let spec = desktop_spec();

    let mut manager = Series::default();
    let mut frame = Series::default();
    let mut ready = Series::default();
    let mut destroy = Series::default();
    // One warm-up that is not counted: first use of the rootfs, page cache, binaries.
    for i in 0..runs + 2 {
        let t = Instant::now();
        let c = mgr.create(&tenant, &spec, None).unwrap();
        let created = t.elapsed();
        let f0 = Instant::now();
        // First frame through the same entry point the stream uses.
        let mut src = c.frame_source().unwrap();
        let (w, h) = src.size().unwrap();
        let px = src.grab(Rect { x: 0, y: 0, w, h }).unwrap();
        assert_eq!(px.len(), usize::from(w) * usize::from(h) * 4);
        let first_frame = f0.elapsed();
        let d0 = Instant::now();
        mgr.destroy(&tenant, c.id(), "bench").unwrap();
        let gone = d0.elapsed();
        if i >= 2 {
            manager.push(created);
            frame.push(first_frame);
            ready.push(created + first_frame);
            destroy.push(gone);
        }
    }

    let totals = timed.total.lock().unwrap().clone();
    let mut backend_s = Series::default();
    for d in totals.iter().skip(2) {
        backend_s.push(*d);
    }
    let mut audit_s = Series::default();
    for d in ta.open.lock().unwrap().iter().skip(2) {
        audit_s.push(*d);
    }
    let mut rows: Vec<(String, Series)> = Vec::new();
    let phases = timed.phases.lock().unwrap().clone();
    let mut by: BTreeMap<&'static str, Series> = BTreeMap::new();
    let mut order: Vec<&'static str> = Vec::new();
    for t in phases.iter().skip(2) {
        for (n, d) in &t.phases {
            if !order.contains(n) {
                order.push(n);
            }
            by.entry(n).or_default().push(*d);
        }
    }
    for n in order {
        rows.push((format!("  {n}"), by.remove(n).unwrap_or_default()));
    }
    let (_, backend_med, _, _) = backend_s.stat();
    rows.insert(0, ("backend.create".into(), backend_s));
    rows.push(("audit.open".into(), audit_s));
    rows.push(("manager.create".into(), manager));
    rows.push(("first frame (after)".into(), frame));
    rows.push(("READY (create+frame)".into(), ready));
    if destroy_note {
        rows.push(("destroy (not create)".into(), destroy));
    }
    let manager_median = rows
        .iter()
        .find(|(n, _)| n == "manager.create")
        .map_or(0.0, |(_, s)| s.stat().1);
    print_table(&format!("tier: {name} ({runs} runs)"), &rows);
    mgr.close_all("bench");
    audit.shutdown();
    TierResult {
        manager_median,
        backend_median: backend_med,
    }
}

/// Warm claims through the manager with the real audit: `claim` is `manager.create`, `claim+frame`
/// adds the first frame. `without audit` isolates what the audit's fsync costs.
fn run_pool_tier<B: Phased + Send + Sync + 'static>(
    name: &str,
    backend: B,
    runs: usize,
    base: &std::path::Path,
    with_audit: bool,
) {
    let timed = Arc::new(Timed {
        inner: backend,
        phases: Mutex::new(Vec::new()),
        total: Mutex::new(Vec::new()),
    });
    let audit = with_audit.then(|| audit_for(base));
    let mut mgr = ComputerManager::new(
        timed,
        ManagerLimits {
            max_total: 8,
            max_per_tenant: 8,
        },
    );
    if let Some(a) = &audit {
        mgr = mgr.with_audit(a.factory());
    }
    let spec = desktop_spec();
    let mgr = mgr
        .with_pool(
            computer_session::PoolConfig::new(Duration::from_secs(600)).class(spec.clone(), 2),
        )
        .unwrap();
    let tenant = computer_session::TenantId::new("bench").unwrap();
    let mut claim = Series::default();
    let mut both = Series::default();
    for i in 0..runs + 2 {
        let end = Instant::now() + Duration::from_secs(30);
        while mgr.pool_stats().unwrap().ready == 0 {
            assert!(Instant::now() < end, "the pool never filled");
            std::thread::sleep(Duration::from_millis(5));
        }
        let t = Instant::now();
        let c = mgr.create(&tenant, &spec, None).unwrap();
        let took = t.elapsed();
        let mut src = c.frame_source().unwrap();
        let (w, h) = src.size().unwrap();
        src.grab(Rect { x: 0, y: 0, w, h }).unwrap();
        let all = t.elapsed();
        assert!(mgr.pool_origin(c.id()).is_some(), "served from the pool");
        mgr.destroy(&tenant, c.id(), "bench").unwrap();
        if i >= 2 {
            claim.push(took);
            both.push(all);
        }
    }
    let rows = vec![
        ("manager.create (claim)".to_string(), claim),
        ("claim + first frame".to_string(), both),
    ];
    print_table(
        &format!(
            "warm: {name}, audit {} ({runs} runs)",
            if with_audit {
                "on (fsynced, anchored)"
            } else {
                "off"
            }
        ),
        &rows,
    );
    mgr.close_all("bench");
    if let Some(a) = audit {
        a.shutdown();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let test_mode = args.iter().any(|a| a == "--test");
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let runs: usize = flag("--runs")
        .and_then(|v| v.parse().ok())
        .unwrap_or(if test_mode { 5 } else { 50 });
    let tiers = flag("--tiers").unwrap_or_else(|| "oci,process".into());
    let check = args.iter().any(|a| a == "--check");
    if !support::can_run("create benchmark") {
        return;
    }
    if let Some(secs) = flag("--hold").and_then(|v| v.parse::<u64>().ok()) {
        // Keeps one Computer up so its bundle can be copied and replayed under strace/perf.
        let r = support::rig();
        let inst = r
            .backend
            .create_with(
                &ComputerId::random().unwrap(),
                &desktop_spec(),
                &CreateOptions::default(),
            )
            .unwrap();
        println!("HOLD {}", inst.dir().display());
        std::thread::sleep(Duration::from_secs(secs));
        return;
    }
    machine();
    let mut oci_med = None;
    if tiers.contains("oci") {
        let r = support::rig_with(|c| {
            c.rootfs_cache = Some(support::rootfs_cache());
        });
        let base = r.base.path().to_path_buf();
        let res = run_tier("container (runc)", r.backend.clone(), runs, &base, true);
        oci_med = Some(res);
    }
    let mut proc_med = None;
    if tiers.contains("process") {
        let d = tempfile::Builder::new()
            .prefix("tcp")
            .tempdir_in("/tmp")
            .unwrap();
        let mut cfg = LocalConfig::new(d.path().join("s"));
        cfg.xvfb = "/usr/bin/Xvfb".into();
        let b = LocalXvfbBackend::new(cfg).unwrap();
        proc_med = Some(run_tier("process (Xvfb child)", b, runs, d.path(), true));
    }
    if args.iter().any(|a| a == "--pool") {
        if tiers.contains("oci") {
            for audit in [true, false] {
                let r = support::rig_with(|c| {
                    c.rootfs_cache = Some(support::rootfs_cache());
                    c.limits.memory_bytes = 256 << 20;
                    c.limits.pids = 256;
                    c.limits.cpu_millis = 2000;
                    c.limits.tmpfs_bytes = 16 << 20;
                });
                let base = r.base.path().to_path_buf();
                run_pool_tier("container (runc)", r.backend.clone(), runs, &base, audit);
            }
        }
        if tiers.contains("process") {
            for audit in [true, false] {
                let d = tempfile::Builder::new()
                    .prefix("tcp")
                    .tempdir_in("/tmp")
                    .unwrap();
                let mut cfg = LocalConfig::new(d.path().join("s"));
                cfg.xvfb = "/usr/bin/Xvfb".into();
                let b = LocalXvfbBackend::new(cfg).unwrap();
                run_pool_tier("process (Xvfb child)", b, runs, d.path(), audit);
            }
        }
    }
    println!("\nload average at end: {}", loadavg());
    if check {
        // Generous thresholds, see docs/desktop/computers/latency-create.md.
        let limit = if cfg!(debug_assertions) { 1.0 } else { 0.5 };
        let mut bad = Vec::new();
        if let Some(r) = &oci_med {
            let max = 250.0 * limit * 2.0;
            if r.manager_median > max {
                bad.push(format!(
                    "container create median {:.1} ms > {max} ms",
                    r.manager_median
                ));
            }
        }
        if let Some(r) = &proc_med {
            let max = 250.0 * limit * 2.0;
            if r.manager_median > max {
                bad.push(format!(
                    "process create median {:.1} ms > {max} ms",
                    r.manager_median
                ));
            }
        }
        let _ = (
            oci_med.map(|r| r.backend_median),
            proc_med.map(|r| r.backend_median),
        );
        if !bad.is_empty() {
            eprintln!("REGRESSION: {}", bad.join("; "));
            std::process::exit(1);
        }
    }
}
