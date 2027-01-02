//! Require a release binary built from this checkout before measuring the current engine.
//! Kept dependency-free apart from serde_json (already used by the harnesses).
use serde_json::{json, Value};
use std::{path::Path, process::Command};

fn checked_output(mut cmd: Command, label: &str) -> Result<String, String> {
    let out = cmd.output().map_err(|e| format!("{label}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{label}: {}: {}", out.status, String::from_utf8_lossy(&out.stderr)));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("{label}: {e}"))
}

fn validate(doctor: &Value, expected_version: &str, expected_sha: &str) -> Result<(), String> {
    if doctor["webfold_version"].as_str() != Some(expected_version) {
        return Err(format!("Webfold version mismatch: expected {expected_version}, got {}", doctor["webfold_version"]));
    }
    if doctor["git_head"].as_str() != Some(expected_sha) {
        return Err(format!("Webfold revision mismatch: expected {expected_sha}, got {}", doctor["git_head"]));
    }
    if doctor["build_profile"] != "release" {
        return Err("Webfold binary is not a release build".into());
    }
    Ok(())
}

pub fn require_current(bin: &str, root: &Path) -> Result<Value, String> {
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).map_err(|e| format!("root manifest: {e}"))?;
    let expected_version = manifest.lines()
        .find_map(|l| l.trim().strip_prefix("version = \"").and_then(|v| v.strip_suffix('"')))
        .ok_or("missing root package version")?;
    let mut git = Command::new("git");
    git.current_dir(root).args(["rev-parse", "HEAD"]);
    let sha = checked_output(git, "checkout HEAD")?;
    let sha = sha.trim();
    if sha.len() != 40 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("invalid Git HEAD: {sha}"));
    }
    let mut dirty = Command::new("git");
    dirty.current_dir(root).args(["diff", "--quiet", "HEAD", "--", "Cargo.toml", "Cargo.lock", "build.rs", "src", "crates", "assets"]);
    if !dirty.status().map_err(|e| format!("check source tree: {e}"))?.success() {
        return Err("tracked Webfold build inputs differ from HEAD; commit before benchmarking".into());
    }
    let mut doctor_cmd = Command::new(bin);
    doctor_cmd.args(["doctor", "--json"]);
    let raw = checked_output(doctor_cmd, "Webfold doctor")?;
    let doctor: Value = serde_json::from_str(&raw).map_err(|e| format!("Webfold doctor JSON: {e}"))?;
    validate(&doctor, expected_version, sha)?;
    let mut hash = Command::new("sha256sum");
    hash.args(["--", bin]);
    let hash = checked_output(hash, "binary SHA-256")?;
    let digest = hash.split_whitespace().next().ok_or("missing binary digest")?;
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid binary SHA-256".into());
    }
    Ok(json!({"doctor": doctor, "binary_sha256": digest, "checkout": sha}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_stale_release_same_version_stale_commit_and_debug() {
        let good = json!({"webfold_version":"0.4.0", "git_head":"current", "build_profile":"release"});
        assert!(validate(&good, "0.4.0", "current").is_ok());
        assert!(validate(&good, "0.5.0", "current").is_err());
        assert!(validate(&good, "0.4.0", "newer").is_err());
        let mut debug = good.clone();
        debug["build_profile"] = json!("debug");
        assert!(validate(&debug, "0.4.0", "current").is_err());
        assert!(validate(&json!({}), "0.4.0", "current").is_err());
    }
}
