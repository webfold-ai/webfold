//! webfold build script — bakes build-time-only facts (git HEAD, pinned dep revisions, the
//! apeiron SourceId-count invariant) into `env!()`-readable compile-time constants, so `webfold
//! doctor` can print them with zero runtime I/O. All of this is real: `git rev-parse HEAD` shells
//! out once at build time (never at `webfold doctor` runtime), and the dep revisions come from
//! `Cargo.toml` (for deps pinned with an explicit `rev = "..."`) or `Cargo.lock` (for `calamine`, which tracks its default branch in Cargo.toml; the lockfile records the resolved commit).

use std::fs;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=Cargo.lock");
    // A worktree has a .git file, while a branch commit changes its ref rather than HEAD.
    for revision in [
        Some("HEAD".to_string()),
        git_output(&["symbolic-ref", "-q", "HEAD"]),
    ] {
        if let Some(path) =
            revision.and_then(|name| git_output(&["rev-parse", "--git-path", &name]))
        {
            println!("cargo:rerun-if-changed={path}");
        }
    }

    let git_sha = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unknown (not a git checkout)".to_string());
    println!("cargo:rustc-env=WEBFOLD_GIT_SHA={git_sha}");

    let cargo_toml = fs::read_to_string("Cargo.toml").unwrap_or_default();
    let cargo_lock = fs::read_to_string("Cargo.lock").unwrap_or_default();

    // wirefold/apeiron pin an explicit `rev = "..."` and superdocuments a `tag = "..."` in Cargo.toml — read it
    // straight from the source of truth a developer would edit.
    let wirefold = toml_pinned_rev(&cargo_toml, "wirefold")
        .unwrap_or_else(|| "rev not found in Cargo.toml".to_string());
    let apeiron = toml_pinned_rev(&cargo_toml, "apeiron")
        .unwrap_or_else(|| "rev not found in Cargo.toml".to_string());
    let superdocuments = toml_pinned_rev(&cargo_toml, "superdocuments")
        .unwrap_or_else(|| "rev not found in Cargo.toml".to_string());

    // transport and calamine are pinned to explicit `rev = "..."` values in Cargo.toml, so read
    // them there. The lockfile is only the fallback for a dependency Cargo.toml does not pin.
    let transport = toml_pinned_rev(&cargo_toml, "transport").unwrap_or_else(|| {
        lock_resolved_rev(&cargo_lock, "transport")
            .map(|r| format!("{r} (unpinned in Cargo.toml — tracks default branch)"))
            .unwrap_or_else(|| "unresolved (no Cargo.lock entry)".to_string())
    });
    let calamine = toml_pinned_rev(&cargo_toml, "calamine").unwrap_or_else(|| {
        lock_resolved_rev(&cargo_lock, "calamine")
            .map(|r| format!("{r} (unpinned in Cargo.toml — tracks default branch)"))
            .unwrap_or_else(|| "unresolved (no Cargo.lock entry)".to_string())
    });

    // One apeiron for the whole graph: `apeiron::map::hashtrinity::Table<K, V>` crosses the API of
    // webfold, superdocuments, wirefold and transport, so two apeiron packages would be two
    // incompatible table types. Cargo already refuses to compile if one crosses a boundary (E0308);
    // counting the resolved `apeiron` packages makes that invariant visible in `doctor`.
    let apeiron_entries = cargo_lock.matches("\nname = \"apeiron\"\n").count();
    let source_id_check = match apeiron_entries {
        1 => "OK — 1 apeiron SourceId in the resolved dependency graph".to_string(),
        n => format!(
            "FAIL — {n} apeiron SourceIds in the resolved dependency graph (want 1); \
             check wirefold/superdocuments/transport haven't drifted onto a different apeiron rev"
        ),
    };

    println!("cargo:rustc-env=WEBFOLD_PIN_WIREFOLD={wirefold}");
    println!("cargo:rustc-env=WEBFOLD_PIN_APEIRON={apeiron}");
    println!("cargo:rustc-env=WEBFOLD_PIN_SUPERDOCUMENTS={superdocuments}");
    println!("cargo:rustc-env=WEBFOLD_PIN_TRANSPORT={transport}");
    println!("cargo:rustc-env=WEBFOLD_PIN_CALAMINE={calamine}");
    println!("cargo:rustc-env=WEBFOLD_SOURCEID_CHECK={source_id_check}");
}

/// Find `name = { ... rev = "<sha>" ... }` in a Cargo.toml body (single-line dependency entries,
/// which is how every git dependency in this crate's Cargo.toml is written).
fn toml_pinned_rev(cargo_toml: &str, name: &str) -> Option<String> {
    let prefix = format!("{name} = {{");
    for line in cargo_toml.lines() {
        let line = line.trim();
        if !line.starts_with(&prefix) {
            continue;
        }
        // A pin is either `rev = "<sha>"` or `tag = "<vX.Y.Z>"` (preferred: a tag survives squash merges).
        if let Some(after) = line.split("rev = \"").nth(1) {
            return after.split('"').next().map(str::to_string);
        }
        let after = line.split("tag = \"").nth(1)?;
        return after.split('"').next().map(|t| format!("tag {t}"));
    }
    None
}

/// Find the resolved git commit for `name` in Cargo.lock: `[[package]]` blocks are separated by
/// that literal marker, so splitting on it and matching the exact `name = "..."` line inside a
/// block avoids matching a substring of some other package's name.
fn lock_resolved_rev(cargo_lock: &str, name: &str) -> Option<String> {
    let want_name = format!("\nname = \"{name}\"\n");
    for block in cargo_lock.split("[[package]]") {
        if !block.contains(&want_name) {
            continue;
        }
        for line in block.lines() {
            if let Some(source) = line.trim().strip_prefix("source = \"") {
                let source = source.trim_end_matches('"');
                return source.rsplit('#').next().map(str::to_string);
            }
        }
    }
    None
}

/// Read a Git fact without interpolating shell code.
fn git_output(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
