//! Claims hygiene: the repository must not make comparative claims it cannot back (see
//! CLAIMS.md). These tests fail if "subsumes" wording, ratio headlines or unlabelled incumbent
//! baselines creep back in.

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn prose_files() -> Vec<PathBuf> {
    let mut files = vec![
        root().join("README.md"),
        root().join("POV_BENCHMARK_REPORT.md"),
    ];
    for e in std::fs::read_dir(root().join("docs")).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "md") {
            files.push(p);
        }
    }
    files
}

#[test]
fn no_subsumption_wording_in_docs_readme_or_source() {
    let banned = [
        "Subsumption Target",
        "Subsumes",
        "Subsuming",
        "subsuming",
        "subsumption",
    ];
    let mut hits = Vec::new();
    for f in prose_files() {
        let text = std::fs::read_to_string(&f).unwrap();
        for b in banned {
            if text.contains(b) {
                hits.push(format!("{}: {b}", f.display()));
            }
        }
    }
    for entry in walkdir::WalkDir::new(root().join("src")) {
        let entry = entry.unwrap();
        if entry.path().extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(entry.path()).unwrap();
            for b in banned {
                if text.contains(b) {
                    hits.push(format!("{}: {b}", entry.path().display()));
                }
            }
        }
    }
    assert!(
        hits.is_empty(),
        "subsumption wording found:\n{}",
        hits.join("\n")
    );
}

#[test]
fn every_doc_carries_the_claims_banner_and_no_ratio_headlines() {
    let re = regex::Regex::new(r"[0-9][0-9,.]*\s*×\s*(?:FASTER|faster|smaller|slower)").unwrap();
    for e in std::fs::read_dir(root().join("docs")).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_none_or(|x| x != "md") {
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(
            text.contains("CLAIMS.md")
                && (text.contains("ASSERTED") || text.contains("Claims status")),
            "{} lacks the claims banner",
            p.display()
        );
        // "N× faster / FASTER" style headlines (the multiplication sign form used in the old docs).
        let hits: Vec<_> = re
            .find_iter(&text)
            .map(|m| m.as_str().to_string())
            .collect();
        assert!(hits.is_empty(), "{}: ratio headlines {hits:?}", p.display());
    }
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

fn run_spbench(dir: &Path) -> (serde_json::Value, String) {
    let json = dir.join("r.json");
    let md = dir.join("r.md");
    let out = Command::new(env!("CARGO_BIN_EXE_webfold-qa-spbench"))
        .args(["--iterations", "20", "--output"])
        .arg(&json)
        .arg("--markdown-output")
        .arg(&md)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (
        serde_json::from_str(&std::fs::read_to_string(json).unwrap()).unwrap(),
        std::fs::read_to_string(md).unwrap(),
    )
}

#[test]
fn spbench_labels_every_baseline_and_computes_no_ratio_from_asserted_ones() {
    let dir = tempfile::tempdir().unwrap();
    let (report, md) = run_spbench(dir.path());
    let benches = report["benchmarks"].as_array().unwrap();
    assert_eq!(benches.len(), 9);
    for b in benches {
        let status = b["baseline"]["status"]
            .as_str()
            .unwrap_or_else(|| panic!("unlabelled baseline: {b}"));
        assert!(
            matches!(status, "asserted" | "measured" | "not_available"),
            "{status}"
        );
        if status != "measured" {
            assert!(
                b["speedup_vs_baseline"].is_null(),
                "ratio from a non-measured baseline: {b}"
            );
        }
        assert!(
            b.get("speedup_vs_incumbent").is_none() && b.get("incumbent_baseline_us").is_none()
        );
    }
    // Without --baselines-dir the pixelmatch figure is asserted, not measured.
    assert_eq!(benches[0]["baseline"]["status"], "asserted");
    // The hand-typed incumbents are all asserted.
    for (i, b) in benches.iter().enumerate().skip(1) {
        assert_eq!(b["baseline"]["status"], "asserted", "benchmark {i}");
    }
    assert!(md.contains("ASSERTED"));
    assert!(
        !md.contains("x faster") && !md.contains("× faster"),
        "ratio headline in markdown"
    );
    assert!(!md.contains("Subsum"));
}

#[test]
fn spbench_with_a_missing_baselines_dir_reports_not_available_instead_of_inventing_a_number() {
    let dir = tempfile::tempdir().unwrap();
    let json = dir.path().join("r.json");
    let out = Command::new(env!("CARGO_BIN_EXE_webfold-qa-spbench"))
        .args(["--iterations", "20", "--baselines-dir"])
        .arg(dir.path().join("no-such-dir"))
        .arg("--output")
        .arg(&json)
        .arg("--markdown-output")
        .arg(dir.path().join("r.md"))
        .output()
        .unwrap();
    assert!(out.status.success());
    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(json).unwrap()).unwrap();
    let b0 = &report["benchmarks"][0];
    assert_eq!(b0["baseline"]["status"], "not_available");
    assert!(b0["speedup_vs_baseline"].is_null());
}

#[test]
fn checked_in_result_files_follow_the_same_rules() {
    let results = read("spbench-results.json");
    assert!(
        !results.contains("speedup_vs_incumbent") && !results.contains("incumbent_baseline_us")
    );
    let gate: serde_json::Value = serde_json::from_str(&read("spbench-gate.json")).unwrap();
    for b in gate["benchmarks"].as_array().unwrap() {
        assert!(
            b["baseline_wall_time_ns"].is_null(),
            "asserted figure used as a baseline: {b}"
        );
        assert!(
            b["speedup_factor"].is_null(),
            "ratio from an asserted figure: {b}"
        );
        assert!(
            b["asserted_baseline_wall_time_ns"].is_u64(),
            "asserted figure must be labelled: {b}"
        );
    }
    let pov = read("POV_BENCHMARK_REPORT.md");
    assert!(pov.contains("ASSERTED"));
    assert!(!pov.contains("x faster") && !pov.contains("faster**"));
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
