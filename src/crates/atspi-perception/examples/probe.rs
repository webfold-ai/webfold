//! Developer probe: starts a Computer with an accessibility bus, runs one program inside it, waits,
//! and prints the accessibility tree the way the perception layer sees it.
//!
//!     cargo run -p atspi-perception --features private-bus --example probe -- [--wait SECS] [--env K=V]... PROGRAM [ARGS...]
//!
//! Not a test and not shipped; it is how the toolkit results in docs/desktop/computers/a11y.md were first
//! looked at.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::field_reassign_with_default
)]

use atspi_perception::{Perception, UiNode};
use computer_session::a11y::A11yBackend;
use computer_session::{
    ComputerManager, ComputerSpec, LocalConfig, LocalXvfbBackend, ManagerLimits, TenantId,
    WorkloadSpec,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn dump(n: &UiNode, depth: usize, out: &mut usize) {
    *out += 1;
    println!(
        "{}{} {:?} {:?}{} {:?}",
        "  ".repeat(depth),
        n.role,
        n.name,
        n.states
            .iter()
            .filter(|s| matches!(
                s.as_str(),
                "focused" | "focusable" | "showing" | "active" | "editable" | "checked"
            ))
            .cloned()
            .collect::<Vec<_>>(),
        if n.truncated == Some(true) {
            " [truncated]"
        } else {
            ""
        },
        n.bounds
    );
    for c in &n.children {
        dump(c, depth + 1, out);
    }
}

/// One line per node: the interfaces `GetInterfaces` lists and the actions `probe` finds.
fn dump_ifaces<'a>(
    p: &'a Perception,
    n: &'a UiNode,
    depth: usize,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + 'a>> {
    Box::pin(async move {
        let caps = atspi_perception::actuate::probe(p, &n.r#ref).await;
        let ifaces = match p.accessible_of(&n.r#ref).await {
            Some(a) => a
                .get_interfaces()
                .await
                .map(|s| {
                    s.iter()
                        .map(|i| format!("{i:?}"))
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_else(|e| format!("error {e}")),
            None => "unreachable".into(),
        };
        if ifaces.contains("Action") {
            if let Some(a) = p.action_of(&n.r#ref).await {
                println!(
                    "{}  Action: get_actions {:?}; get_name(0) {:?}; get_name(1) {:?}; get_description(0) {:?}",
                    "  ".repeat(depth),
                    a.get_actions().await.map(|v| v.iter().map(|x| x.name.clone()).collect::<Vec<_>>()),
                    a.get_name(0).await,
                    a.get_name(1).await,
                    a.get_description(0).await,
                );
            }
        }
        println!(
            "{}{} {:?}: [{ifaces}] actions={:?} editable={} text={:?}",
            "  ".repeat(depth),
            n.role,
            n.name,
            caps.actions,
            caps.editable,
            caps.text
        );
        for c in &n.children {
            dump_ifaces(p, c, depth + 1).await;
        }
    })
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut wait = 6u64;
    let mut env = Vec::new();
    let mut reads = Vec::new();
    let mut no_landlock = false;
    let mut log = false;
    let mut shm = false;
    let mut bench = false;
    let mut big = false;
    let mut execs = Vec::new();
    let mut no_seccomp = false;
    loop {
        match args.first().map(String::as_str) {
            Some("--wait") => {
                args.remove(0);
                wait = args.remove(0).parse().unwrap();
            }
            Some("--read") => {
                args.remove(0);
                reads.push(std::path::PathBuf::from(args.remove(0)));
            }
            Some("--exec") => {
                args.remove(0);
                execs.push(std::path::PathBuf::from(args.remove(0)));
            }
            Some("--shm") => {
                args.remove(0);
                shm = true;
            }
            Some("--bench") => {
                args.remove(0);
                bench = true;
            }
            Some("--big") => {
                args.remove(0);
                big = true;
            }
            Some("--no-seccomp") => {
                args.remove(0);
                no_seccomp = true;
            }
            Some("--log") => {
                args.remove(0);
                log = true;
            }
            Some("--no-landlock") => {
                args.remove(0);
                no_landlock = true;
            }
            Some("--env") => {
                args.remove(0);
                let kv = args.remove(0);
                let (k, v) = kv.split_once('=').unwrap();
                env.push((k.to_string(), v.to_string()));
            }
            _ => break,
        }
    }
    if args.first().map(String::as_str) == Some("--attach") {
        let p = Perception::connect_address(&args[1], Duration::from_secs(5))
            .await
            .unwrap();
        let tree = p.snapshot(14).await.unwrap();
        let mut n = 0;
        dump(&tree, 0, &mut n);
        eprintln!("{n} nodes");
        return;
    }
    let program = args.remove(0);
    let dir = tempfile::Builder::new().prefix("probe").tempdir().unwrap();
    let root = dir.path().join("s");
    let local = LocalXvfbBackend::new(LocalConfig::new(root.clone())).unwrap();
    let backend = A11yBackend::new(local, root);
    let mgr = ComputerManager::new(Arc::new(backend), ManagerLimits::default());
    let mut hardening = computer_session::Hardening::default();
    hardening.extra_read_paths = reads;
    hardening.extra_exec_paths = execs;
    if shm {
        hardening.extra_shm_dirs = vec!["/dev/shm".into()];
    }
    if no_landlock {
        hardening.landlock = computer_session::LandlockMode::Off;
    }
    if no_seccomp {
        hardening.seccomp.mode = computer_session::EnforceMode::Off;
    }
    let spec = ComputerSpec {
        hardening,
        width: 1024,
        height: 768,
        a11y: true,
        ..ComputerSpec::default()
    };
    let c = mgr
        .create(&TenantId::new("probe").unwrap(), &spec, None)
        .unwrap();
    let wrapped: Vec<String>;
    let (program, args) = if log {
        // Workload output is discarded by the backend; keep it in the Computer's tmp for a look.
        let mut v = vec![
            "-c".to_string(),
            "exec \"$0\" \"$@\" > \"$TMPDIR/out.log\" 2>&1".to_string(),
            program,
        ];
        v.extend(args);
        wrapped = v;
        ("/bin/sh".to_string(), wrapped)
    } else {
        (program, args)
    };
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut w = WorkloadSpec::new(&program, &argv);
    w.env = env;
    if big {
        // A browser reserves terabytes of address space and starts hundreds of threads.
        w.limits.address_space_bytes = u64::MAX;
        w.limits.processes = 4096;
        w.limits.open_files = 4096;
    }
    let id = c.exec(&w).unwrap();
    eprintln!("a11y {}", c.a11y_address().unwrap());
    eprintln!(
        "workload {id:?}; display {:?}",
        c.x11_addr().map(|a| a.display_string())
    );
    let p = Perception::connect_address(&c.a11y_address().unwrap(), Duration::from_secs(5))
        .await
        .unwrap();
    let end = Instant::now() + Duration::from_secs(wait);
    while Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    if bench {
        for a in p.applications().await.unwrap() {
            let t = Instant::now();
            let n = p.cache_size(&a.node_ref.bus_name).await;
            eprintln!("cache of {}: {:?} items in {:?}", a.name, n, t.elapsed());
            for l in p
                .cache_listing(&a.node_ref.bus_name)
                .await
                .unwrap_or_default()
                .iter()
                .take(12)
            {
                eprintln!("    {l}");
            }
        }
        for (conc, cache) in [
            (1, false),
            (2, false),
            (4, false),
            (8, false),
            (32, false),
            (1, true),
            (8, true),
            (32, true),
        ] {
            let p = Perception::connect_address(&c.a11y_address().unwrap(), Duration::from_secs(5))
                .await
                .unwrap()
                .with_concurrency(conc)
                .with_cache(cache);
            p.snapshot(14).await.unwrap();
            let mut ms = Vec::new();
            for _ in 0..4 {
                let t = Instant::now();
                p.snapshot(14).await.unwrap();
                ms.push(t.elapsed().as_millis());
            }
            ms.sort();
            eprintln!(
                "concurrency {conc:>2} cache {cache:<5}: median {} ms {ms:?}",
                ms[ms.len() / 2]
            );
        }
    }
    let t = Instant::now();
    let tree = p.snapshot(14).await.unwrap();
    let took = t.elapsed();
    let mut n = 0;
    if std::env::var("PROBE_IFACES").is_ok() {
        dump_ifaces(&p, &tree, 0).await;
    }
    dump(&tree, 0, &mut n);
    eprintln!("{n} nodes in {took:?}; status {:?}", c.status().workloads);
    if log {
        let text = std::fs::read_to_string(
            dir.path()
                .join("s")
                .join(c.id().as_str())
                .join("tmp/out.log"),
        )
        .unwrap_or_default();
        eprintln!("--- workload output ---\n{text}");
    }
}
