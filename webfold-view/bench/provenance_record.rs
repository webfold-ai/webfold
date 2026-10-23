//! `bench/provenance_record.rs` — provenance JSON generator + verifier.
//!
//! Generates the per-fixture-run provenance record (PLAN.md M3.5). The
//! record carries everything the harness needs to reproduce a score:
//! the git commit of every repo it touched (webfold, webfold-view,
//! bench fixtures, registry), the rustc version, the binary path,
//! the fixture SHA-256, the command line, and a wall-clock stamp.
//!
//! Schema (JSON):
//!
//! ```json
//! {
//!   "schema_version": "1.0.0",
//!   "tool": "bench/provenance_record.rs",
//!   "runs": [
//!     {
//!       "fixture_id": "html/minimal",
//!       "fixture_path": "html/minimal.html",
//!       "fixture_sha256": "...",
//!       "git_commits": {
//!         "webfold": "...",
//!         "webfold-view": "...",
//!         "fixture_registry_sha256": "..."
//!       },
//!       "rustc_version": "rustc 1.96.0 (...)",
//!       "binary_path": ".../release/quality_parity",
//!       "command": "...",
//!       "wall_ms": 12,
//!       "timestamp_utc": "2026-09-30"
//!     }
//!   ]
//! }
//! ```
//!
//! `--verify` mode asserts every required field is present and non-
//! empty for every run. The negative mutation control
//! `tools/webfold-view/mutants/provenance_record_missing_field.sh`
//! strips one git-commits field and expects `--verify` to flip RED.

#![allow(clippy::needless_raw_string_hashes)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

const REGISTRY_JSON: &str = "bench/fixtures/registry.json";
const REGISTRY_SHA256: &str = "bench/fixtures/registry.sha256";

const REQUIRED_GIT_KEYS: &[&str] = &["webfold", "webfold-view", "fixture_registry_sha256"];

#[derive(Debug)]
struct Run<'a> {
    fixture_id: &'a str,
    fixture_path: &'a str,
    fixture_sha256: &'a str,
    git_commits: BTreeMap<&'a str, String>,
    rustc_version: String,
    binary_path: String,
    command: String,
    wall_ms: u64,
    timestamp_utc: String,
}

fn git_head(repo_dir: &Path) -> Option<String> {
    let out = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(repo_dir)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn rustc_version() -> String {
    Command::new("rustc")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

fn binary_path() -> String {
    std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "unknown".to_string())
}

fn today_utc() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86_400;
    let z = days as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02}", y, m, d)
}

fn load_registry() -> Result<Vec<serde_json::Value>, String> {
    let raw = std::fs::read_to_string(REGISTRY_JSON)
        .map_err(|e| format!("cannot read {REGISTRY_JSON}: {e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("parse {REGISTRY_JSON}: {e}"))?;
    let fixtures = v
        .get("fixtures")
        .and_then(|f| f.as_array())
        .ok_or_else(|| format!("{REGISTRY_JSON} has no `fixtures` array"))?;
    Ok(fixtures.clone())
}

fn registry_sha256() -> Option<String> {
    let raw = std::fs::read_to_string(REGISTRY_SHA256).ok()?;
    // Each line is `<hex> *<path>`. Take the first hex.
    for line in raw.lines() {
        let mut parts = line.splitn(2, ' ');
        let hex = parts.next()?;
        if !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(hex.to_string());
        }
    }
    None
}

fn build_runs() -> Result<Vec<Run<'static>>, String> {
    let fixtures = load_registry()?;
    // The webfold revision recorded is the one this binary was COMPILED against, read from
    // `Cargo.lock` (`webfold_view::acquire::locked_webfold_rev`). An earlier version probed
    // sibling checkouts (`WEBFOLD_DIR`, `/home/ctown/projects/webfold`, `../webfold`) and
    // recorded that checkout's HEAD, which is whatever a developer happened to have, not
    // the pinned dependency; when none existed it recorded "unknown" and `--verify` still
    // passed.
    let webfold_commit = fs::read_to_string("Cargo.lock")
        .ok()
        .and_then(|lock| webfold_view::acquire::locked_webfold_rev(&lock))
        .unwrap_or_else(|| "unknown".to_string());
    let view_commit = git_head(Path::new(".")).unwrap_or_else(|| "unknown".to_string());
    let reg_sha = registry_sha256().unwrap_or_else(|| "unknown".to_string());

    let started = Instant::now();
    let mut runs = Vec::new();
    let mut errors = Vec::new();
    for f in &fixtures {
        let id = match f.get("id").and_then(|v| v.as_str()) {
            Some(s) => s.to_string(),
            None => {
                errors.push("fixture missing `id`".to_string());
                continue;
            }
        };
        let path = match f.get("path").and_then(|v| v.as_str()) {
            Some(s) => s.to_string(),
            None => {
                errors.push(format!("{id}: missing `path`"));
                continue;
            }
        };
        let sha = match f.get("sha256").and_then(|v| v.as_str()) {
            Some(s) => s.to_string(),
            None => {
                errors.push(format!("{id}: missing `sha256`"));
                continue;
            }
        };

        let mut git_commits: BTreeMap<&'static str, String> = BTreeMap::new();
        git_commits.insert("webfold", webfold_commit.clone());
        git_commits.insert("webfold-view", view_commit.clone());
        git_commits.insert("fixture_registry_sha256", reg_sha.clone());

        runs.push(Run {
            fixture_id: Box::leak(id.into_boxed_str()),
            fixture_path: Box::leak(path.into_boxed_str()),
            fixture_sha256: Box::leak(sha.into_boxed_str()),
            git_commits,
            rustc_version: rustc_version(),
            binary_path: binary_path(),
            command: std::env::args().collect::<Vec<_>>().join(" "),
            wall_ms: 0, // filled in after build
            timestamp_utc: today_utc(),
        });
    }

    if !errors.is_empty() {
        return Err(format!(
            "{} error(s):\n  - {}",
            errors.len(),
            errors.join("\n  - ")
        ));
    }

    let wall = started.elapsed().as_millis() as u64;
    for r in &mut runs {
        r.wall_ms = wall;
    }
    Ok(runs)
}

fn render_json(runs: &[Run]) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str("  \"schema_version\": \"1.0.0\",\n");
    out.push_str("  \"tool\": \"bench/provenance_record.rs\",\n");
    out.push_str("  \"runs\": [\n");
    for (i, r) in runs.iter().enumerate() {
        let comma = if i + 1 < runs.len() { "," } else { "" };
        out.push_str("    {\n");
        out.push_str(&format!(
            "      \"fixture_id\": \"{}\",\n",
            json_escape(r.fixture_id)
        ));
        out.push_str(&format!(
            "      \"fixture_path\": \"{}\",\n",
            json_escape(r.fixture_path)
        ));
        out.push_str(&format!(
            "      \"fixture_sha256\": \"{}\",\n",
            json_escape(r.fixture_sha256)
        ));
        out.push_str("      \"git_commits\": {\n");
        let total = r.git_commits.len();
        for (idx, (k, v)) in r.git_commits.iter().enumerate() {
            let comma = if idx + 1 < total { "," } else { "" };
            out.push_str(&format!(
                "        \"{}\": \"{}\"{}\n",
                json_escape(k),
                json_escape(v),
                comma
            ));
        }
        out.push_str("      },\n");
        out.push_str(&format!(
            "      \"rustc_version\": \"{}\",\n",
            json_escape(&r.rustc_version)
        ));
        out.push_str(&format!(
            "      \"binary_path\": \"{}\",\n",
            json_escape(&r.binary_path)
        ));
        out.push_str(&format!(
            "      \"command\": \"{}\",\n",
            json_escape(&r.command)
        ));
        out.push_str(&format!("      \"wall_ms\": {},\n", r.wall_ms));
        out.push_str(&format!(
            "      \"timestamp_utc\": \"{}\"\n",
            json_escape(&r.timestamp_utc)
        ));
        out.push_str(&format!("    }}{comma}\n"));
    }
    out.push_str("  ]\n");
    out.push_str("}\n");
    out
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn verify(runs: &[Run]) -> Result<(), String> {
    let mut errors = Vec::new();
    for r in runs {
        if r.fixture_id.is_empty() {
            errors.push("fixture_id empty".to_string());
        }
        if r.fixture_path.is_empty() {
            errors.push(format!("{}: fixture_path empty", r.fixture_id));
        }
        if r.fixture_sha256.is_empty() {
            errors.push(format!("{}: fixture_sha256 empty", r.fixture_id));
        }
        for k in REQUIRED_GIT_KEYS {
            let v = r.git_commits.get(*k).map(|s| s.as_str()).unwrap_or("");
            if v.is_empty() || v == "unknown" {
                errors.push(format!(
                    "{}: git_commits.{k} missing, empty or \"unknown\"",
                    r.fixture_id
                ));
            }
        }
        if r.rustc_version.is_empty() {
            errors.push(format!("{}: rustc_version empty", r.fixture_id));
        }
        if r.binary_path.is_empty() {
            errors.push(format!("{}: binary_path empty", r.fixture_id));
        }
        if r.timestamp_utc.is_empty() {
            errors.push(format!("{}: timestamp_utc empty", r.fixture_id));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} provenance field violation(s):\n  - {}",
            errors.len(),
            errors.join("\n  - ")
        ))
    }
}

fn main() -> std::process::ExitCode {
    let mut check_mode = false;
    let mut out_path: Option<std::path::PathBuf> = None;
    for a in std::env::args().skip(1) {
        if a == "--verify" {
            check_mode = true;
        } else if let Some(rest) = a.strip_prefix("--out=") {
            out_path = Some(std::path::PathBuf::from(rest));
        }
    }

    let runs = match build_runs() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("FAIL: {e}");
            return std::process::ExitCode::from(2);
        }
    };

    if check_mode {
        match verify(&runs) {
            Ok(()) => {
                println!(
                    "PASS: {} run(s) have all required provenance fields",
                    runs.len()
                );
                std::process::ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("FAIL: {e}");
                std::process::ExitCode::from(1)
            }
        }
    } else {
        let json = render_json(&runs);
        if let Some(p) = out_path {
            if let Err(e) = std::fs::write(&p, &json) {
                eprintln!("FAIL: write {}: {e}", p.display());
                return std::process::ExitCode::from(2);
            }
        }
        println!("{json}");
        std::process::ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_with(webfold: &str) -> Run<'static> {
        let mut git_commits = BTreeMap::new();
        git_commits.insert("webfold", webfold.to_string());
        git_commits.insert("webfold-view", "abc123".to_string());
        git_commits.insert("fixture_registry_sha256", "def456".to_string());
        Run {
            fixture_id: "f",
            fixture_path: "f.html",
            fixture_sha256: "00",
            git_commits,
            rustc_version: "rustc x".to_string(),
            binary_path: "/bin/x".to_string(),
            command: "x".to_string(),
            wall_ms: 0,
            timestamp_utc: "2026-10-09".to_string(),
        }
    }

    #[test]
    fn verify_accepts_a_fully_populated_run() {
        verify(&[run_with("8b164d61ada2642aceac9df5d937fc8c2eb87502")]).unwrap();
    }

    #[test]
    fn verify_rejects_unknown_and_empty_commits() {
        let err = verify(&[run_with("unknown")]).unwrap_err();
        assert!(err.contains("git_commits.webfold"), "{err}");
        assert!(verify(&[run_with("")]).is_err());
    }

    #[test]
    fn the_checked_in_lockfile_yields_the_pinned_webfold_rev() {
        let lock = include_str!("../Cargo.lock");
        let rev = webfold_view::acquire::locked_webfold_rev(lock).expect("webfold in Cargo.lock");
        assert_eq!(rev.len(), 40, "full commit expected, got {rev}");
    }
}
