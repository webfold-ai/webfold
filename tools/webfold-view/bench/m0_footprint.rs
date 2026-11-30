//! M0.5 — cold-start + resident-RSS measurement harness (`PLAN.md` M0.5, `SPEC.md`
//! §6.3, `CLAIMS.md` C5/C6).
//!
//! Reads `/proc/self/status` `VmRSS` before and after driving the real M0 L3->L4
//! path (convert + structured-surface query + host-api open/close) over a
//! generated fixture large enough to produce a measurable RSS delta. Linux-only
//! (`/proc/self/status` is a Linux-specific interface); this bench binary does not
//! attempt a portable fallback.
//!
//! This is `webfold-view`'s *first* self-measurement (`SPEC.md` §6.3: "the
//! footprint/fidelity half has no run" before this task). There is no baseline
//! column yet — a Chromium-via-CDP baseline is M3.3's job (`PLAN.md`), not M0's.
//! `bench/README.md` records this run's numbers, hardware, and that honestly-absent
//! baseline per `AGENTS.md` §3's evidence-grade discipline.

use std::time::Instant;

/// Read `VmRSS` (resident set size) from `/proc/self/status`, in kB. `None` if this
/// is not Linux (or `/proc` is unavailable) — callers must not treat `None` as 0.
fn read_vm_rss_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest.trim().trim_end_matches("kB").trim().parse().ok();
        }
    }
    None
}

/// Build an HTML fixture large enough that converting + querying it produces a
/// measurable RSS delta above sampling noise (single-digit-kB page-granularity
/// jitter would otherwise make a strict before/after comparison flaky).
fn generate_fixture(paragraphs: usize) -> Vec<u8> {
    let mut html = String::from("<html><body><h1>Cold-start fixture</h1>");
    for i in 0..paragraphs {
        html.push_str(&format!(
            "<p>Paragraph {i} of the M0.5 cold-start footprint fixture body text, \
             repeated to grow the DocumentGraph enough to give the RSS sampler a \
             real, measurable delta to observe instead of noise.</p>"
        ));
    }
    html.push_str("</body></html>");
    html.into_bytes()
}

struct Measurement {
    cold_start_us: u128,
    rss_before_kb: Option<u64>,
    rss_after_kb: Option<u64>,
}

/// Drive the real M0 L3(convert)->L4(structured_surface, host_api) path once,
/// sampling `VmRSS` immediately before generating the workload and again
/// immediately after it completes. Acquisition (M0.2, network-shaped) is
/// intentionally excluded from this bench's cold path — a loopback-only fetch
/// would not represent a real cold-start network cost, and a real network fetch
/// would make the RSS delta assertion dependent on an external host.
fn measure_cold_start_and_rss() -> Measurement {
    let rss_before_kb = read_vm_rss_kb();
    let start = Instant::now();

    let fixture = generate_fixture(4000);
    let api = webfold::view::host_api::HostApi::new();
    let handle = api.open(&fixture);
    let converted = webfold::view::convert::convert("html", &fixture).expect("convert fixture");
    let _titles = webfold::view::structured_surface::query(
        &converted.graph,
        &webfold::view::structured_surface::Selector::kind(
            webfold::view::structured_surface::RegionKind::Title,
        ),
    );

    let cold_start_us = start.elapsed().as_micros();
    // Sample RSS after the workload completes, not before it starts — the fault
    // this task's negative mutation control targets is exactly reading VmRSS only
    // once, at process start, instead of bracketing the real load.
    let rss_after_kb = read_vm_rss_kb();
    let _ = api.close(handle);

    Measurement {
        cold_start_us,
        rss_before_kb,
        rss_after_kb,
    }
}

fn main() {
    let report = std::env::args().any(|a| a == "--report" || a == "--check");
    let m = measure_cold_start_and_rss();

    println!("webfold-view M0 footprint measurement");
    println!("cold_start_us={}", m.cold_start_us);
    println!("rss_before_kb={:?}", m.rss_before_kb);
    println!("rss_after_kb={:?}", m.rss_after_kb);

    match (m.rss_before_kb, m.rss_after_kb) {
        (Some(before), Some(after)) => {
            if after <= before {
                eprintln!(
                    "RSS delta check FAILED: after ({after} kB) <= before ({before} kB) \
                     — sampler must read after load, not before"
                );
                std::process::exit(1);
            }
            println!("rss_delta_kb={}", after - before);
        }
        _ => {
            eprintln!(
                "RSS delta check FAILED: /proc/self/status VmRSS unavailable on this platform"
            );
            std::process::exit(1);
        }
    }

    if report {
        println!(
            "evidence grade: measured (this run) — record cold_start_us/rss_delta_kb, \
             named hardware, and date in bench/README.md per AGENTS.md §3; no baseline \
             column yet (Chromium-via-CDP baseline is M3.3, not M0)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rss_after_load_is_sampled_after_the_workload_not_at_process_start() {
        let m = measure_cold_start_and_rss();
        let before = m
            .rss_before_kb
            .expect("VmRSS before-sample requires /proc/self/status (Linux)");
        let after = m
            .rss_after_kb
            .expect("VmRSS after-sample requires /proc/self/status (Linux)");
        assert!(
            after > before,
            "rss sampler must read after load, not at process start: before={before}kB after={after}kB"
        );
    }
}
