//! Claims hygiene: the repository must not make comparative claims it cannot back (see
//! CLAIMS.md). The ledger itself and the gate's recorded RSS are checked here.
//!
//! The prose/doc scans and the `spbench-qa` benchmark tests that used to live in this file were
//! dropped when the crate was absorbed from its archived repository: they read README.md, docs/,
//! POV_BENCHMARK_REPORT.md and spbench-*.json, and ran the `spbench-qa` binary (which benchmarks the
//! fraud subsystem that stayed behind). None of those exist in this crate.

use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

#[test]
fn claims_ledger_exists_with_the_required_sections() {
    let c = read("CLAIMS.md");
    for needle in [
        "## 1. Ledger",
        "Forbidden claims",
        "Required grade",
        "Current status",
    ] {
        assert!(c.contains(needle), "CLAIMS.md missing {needle}");
    }
}

#[test]
fn gate_records_a_real_rss_not_a_constant() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_webfold-qa"))
        .current_dir(dir.path())
        .args(["gate", "--junit-out", "j.xml", "--spbench-out", "s.json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("s.json")).unwrap()).unwrap();
    for b in v["benchmarks"].as_array().unwrap() {
        let rss = b["memory_rss_bytes"].as_u64().unwrap();
        assert_ne!(rss, 8 * 1024 * 1024);
        assert_ne!(rss, 4 * 1024);
        assert_ne!(rss, 16 * 1024);
        assert!(b["baseline_wall_time_ns"].is_null() && b["speedup_factor"].is_null());
        assert!(b["asserted_baseline_wall_time_ns"].is_u64());
    }
}
