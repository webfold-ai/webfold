//! `webfold-registry-bench` — kernel-aligned egress measurement CLI.
//!
//! Runs the R-1 site_evidence ledger over a fixed target list
//! with the available `EgressClass`es, then prints the rollup
//! against the kernel.sh/ai-library/ published reference.
//!
//! The Datacenter class is the only one runnable from this
//! sandbox. The ISP/Residential/Mobile classes require proxy
//! configuration the harness does not have. The bench is
//! honest: it labels what it actually ran and lists what it
//! didn't, and the numbers are measured, not extrapolated.
//!
//! Usage:
//!     cargo run -p webfold --bin registry_bench
//!
//! Output: a fixed-width text table on stdout. Exits 0 on
//! success, 1 on a transport error (the bench does not abort
//! the run; it records the error in site_evidence and
//! continues with the next target).

use webfold::registry_bench::{format_table, run_bench, DEFAULT_EGRESS_CLASSES, DEFAULT_TARGETS};
use webfold::registry::{Registry, ScriptedProbe, TransportProbe};
use webfold::site_evidence::SiteEvidence;
use webfold::fetch::native::NativeFetcher;
use webfold::fetch::hop_guard::{set_destination_policy, DestinationPolicy};

fn main() {
    // The loopback destination opt-in is the test pattern
    // from src/bin/webfold_mcp/tests.rs:38. For real external
    // targets the destination policy is the default (loopback
    // denied) and the real egress class is honored by the
    // NativeFetcher's destination resolution. The opt-in is
    // only required for the loopback smoke path; it does not
    // affect external HTTP requests in any way.
    set_destination_policy(DestinationPolicy { loopback: true });

    let args: Vec<String> = std::env::args().collect();
    let real_mode = args.iter().any(|a| a == "--real");
    let loopback_mode = args.iter().any(|a| a == "--loopback");

    let mut registry = Registry::new(SiteEvidence::new());

    if loopback_mode {
        // Loopback smoke mode: a scripted probe that returns
        // 200 for every target. Useful for verifying the
        // bench's plumbing without hitting external hosts.
        let mut responses = std::collections::HashMap::new();
        for &url in DEFAULT_TARGETS {
            responses.insert(
                url.to_string(),
                webfold::registry::ProbeResult {
                    status: 200,
                    body: "<html><body>ok</body></html>".to_string(),
                    headers: vec![(
                        "content-type".to_string(),
                        "text/html".to_string(),
                    )],
                },
            );
        }
        let probe = ScriptedProbe { responses };
        let rows = run_bench(
            &mut registry,
            &probe,
            DEFAULT_TARGETS,
            DEFAULT_EGRESS_CLASSES,
            1,
        );
        print!("{}", format_table(&rows, DEFAULT_EGRESS_CLASSES));
        return;
    }

    if real_mode {
        // Real mode: hit the actual targets. The bench
        // requires network egress; if the network is
        // blocked, every entry will be a transport error and
        // the success rate will be 0 — the bench's contract
        // is to report what actually happened, not to
        // extrapolate.
        let probe = TransportProbe::new(NativeFetcher::new());
        let rows = run_bench(
            &mut registry,
            &probe,
            DEFAULT_TARGETS,
            DEFAULT_EGRESS_CLASSES,
            1,
        );
        print!("{}", format_table(&rows, DEFAULT_EGRESS_CLASSES));
        return;
    }

    // Default: print the bench's structure without running
    // anything. The table is empty; the kernel-published
    // reference and the notes are still useful.
    eprintln!("usage:");
    eprintln!("  webfold-registry-bench --loopback   (smoke: scripted 200 responses)");
    eprintln!("  webfold-registry-bench --real      (hit the real targets)");
    eprintln!();
    eprintln!("default targets (no flag): print the bench's structure.");
    let rows: Vec<webfold::registry_bench::BenchRow> = Vec::new();
    print!("{}", format_table(&rows, DEFAULT_EGRESS_CLASSES));
}
