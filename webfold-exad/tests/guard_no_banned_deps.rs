//! Mechanical guard for the webfold-exad standing-rule policy.
//!
//! The owner policy recorded in `webfold-exad/AGENTS.md` §2 bans two crates
//! from this crate's adapter code:
//!
//! * `serde_json` — hashtrinity replaces it in the Ptyktos substrate
//! * `reqwest`   — Ptyktos/transport replaces it as the HTTP client
//!
//! This test enforces the ban at three layers:
//!
//! 1. the crate's own `Cargo.toml` must not declare either crate as a
//!    (dev-/build-)dependency, under ANY spelling: plain key, renamed
//!    (`package = "serde_json"`), table form (`[dependencies.serde_json]`) or a
//!    target-specific table;
//! 2. the resolved dependency graph (`cargo tree`, normal+build+dev edges) must
//!    not contain either crate, which also catches a transitive arrival and
//!    fails closed if Cargo cannot resolve the graph; and
//! 3. no source file under `src/` may contain a `use serde_json` or
//!    `use reqwest` declaration.
//!
//! All checks run as plain `#[test]`s, so the gate is
//! `cargo test -p webfold-exad`. The negative control in
//! `AGENTS.md` §3.4 walks through red→green for each layer in turn.
//! Layer 1 was bypassable (renamed and table-form dependencies passed) until
//! the coordinator's probe on 2026-10-07 found it; layer 2 closes that class.

use std::fs;
use std::path::{Path, PathBuf};

/// The two banned crates. Centralised so the tests below cannot drift apart.
const BANNED_CRATES: &[&str] = &["serde_json", "reqwest"];

/// `CARGO_MANIFEST_DIR` is set by Cargo at compile time to the directory of
/// the crate's `Cargo.toml`. This test is part of the `webfold-exad` crate,
/// so it points at the directory the guard is meant to police.
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn cargo_toml_path() -> PathBuf {
    crate_dir().join("Cargo.toml")
}

fn src_dir() -> PathBuf {
    crate_dir().join("src")
}

/// Parse the crate's `Cargo.toml` and return the set of crate names that
/// appear as direct dependencies in any of the dependency tables
/// (`[dependencies]`, `[dev-dependencies]`, `[build-dependencies]`).
///
/// We intentionally re-implement the minimum TOML subset we need rather
/// than pulling in a TOML parser: this crate is dependency-free by owner
/// decision (see `AGENTS.md` §1.2), and the relevant table shape is
/// `name = "version"` or `name = { ... }` lines.
fn declared_dependency_names(toml_text: &str) -> Vec<String> {
    const TABLES: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];

    // Both the KEY a dependency is declared under and the real PACKAGE it
    // resolves to are returned: `sj = { package = "serde_json" }` must be
    // reported as `serde_json`, and the table form `[dependencies.serde_json]`
    // carries the name in the header, not in a key.
    let mut in_target_table = false;
    let mut names = Vec::new();
    for raw_line in toml_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            // `[dependencies]`, `[dev-dependencies]`, `[build-dependencies]`,
            // their target-specific forms (`[target.'cfg(unix)'.dependencies]`)
            // and every table form (`[dependencies.foo]`,
            // `[target.x.dev-dependencies.foo]`).
            let header = line.trim_matches('[').trim_matches(']').trim();
            let segments: Vec<&str> = header.split('.').map(|s| s.trim()).collect();
            in_target_table = false;
            if let Some(i) = segments.iter().position(|s| TABLES.contains(s)) {
                in_target_table = true;
                if let Some(name) = segments.get(i + 1) {
                    let name = name.trim_matches(['"', '\'']);
                    if !name.is_empty() {
                        names.push(name.to_string());
                    }
                }
            }
            continue;
        }
        if !in_target_table {
            continue;
        }
        // A `package = "real-name"` rename can sit on any line of a
        // dependency (inline table or a table-form body), so look at every
        // line before the continuation-line skip below.
        if let Some(real) = package_rename(line) {
            names.push(real);
        }
        // First whitespace-separated token on a non-continuation line is
        // the dependency name. Lines starting with whitespace are
        // continuations of the previous table row and are skipped here.
        if raw_line.starts_with(char::is_whitespace) {
            continue;
        }
        let name = line
            .split(['=', ' '])
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"');
        if !name.is_empty() {
            names.push(name.to_string());
        }
    }
    names
}

/// Extract the value of a `package = "name"` key from one TOML line, whether it
/// stands alone (table form) or sits inside an inline table
/// (`sj = { version = "1", package = "serde_json" }`). Conservative on purpose:
/// any `package` key followed by `=` and a quoted string counts.
fn package_rename(line: &str) -> Option<String> {
    let mut rest = line;
    while let Some(pos) = rest.find("package") {
        let before_ok = rest[..pos]
            .chars()
            .next_back()
            .map_or(true, |c| !(c.is_alphanumeric() || c == '_' || c == '-'));
        let after = rest[pos + "package".len()..].trim_start();
        if before_ok {
            if let Some(after_eq) = after.strip_prefix('=') {
                let value = after_eq.trim_start();
                let quote = value.chars().next();
                if let Some(q) = quote.filter(|c| *c == '"' || *c == '\'') {
                    let inner = &value[1..];
                    if let Some(end) = inner.find(q) {
                        return Some(inner[..end].to_string());
                    }
                }
            }
        }
        rest = &rest[pos + "package".len()..];
    }
    None
}

/// Walk `src/` and return the list of `.rs` files (relative to `src/`).
fn walk_rs_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(it) => it,
            // `src/` is part of the crate; an IO error here is a real
            // problem and should fail the test, not be silently ignored.
            Err(e) => panic!("guard could not read {}: {e}", dir.display()),
        };
        for entry in entries {
            let entry = entry.expect("read_dir entry");
            let path = entry.path();
            let ft = entry
                .file_type()
                .unwrap_or_else(|e| panic!("file_type for {}: {e}", path.display()));
            if ft.is_dir() {
                stack.push(path);
            } else if ft.is_file()
                && path.extension().and_then(|s| s.to_str()) == Some("rs")
            {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// Look for `use serde_json` or `use reqwest` (with optional leading
/// whitespace and an optional `::` path prefix on a multi-segment use).
///
/// The check is conservative: any line whose first non-whitespace token
/// is the banned crate name is a violation, even if it would not compile
/// (the guard is about policy, not about whether the code is well-formed).
fn banned_use_in_source(source: &str) -> Vec<&'static str> {
    let mut hits = Vec::new();
    for line in source.lines() {
        let trimmed = line.trim_start();
        // Only the `use` declaration shape is the one Part 3b §10.2 calls
        // out; we deliberately do not match `serde_json::from_str` as a
        // free path because the standing rule is "no `serde_json` in our
        // adapter code" and a `use` line is the obvious entry point a
        // reviewer would catch.
        let after_use = match trimmed.strip_prefix("use ") {
            Some(rest) => rest,
            None => continue,
        };
        let first_segment = after_use
            .split([':', ',', ' ', '{', '}'])
            .next()
            .unwrap_or("")
            .trim();
        for banned in BANNED_CRATES {
            if first_segment == *banned {
                hits.push(*banned);
            }
        }
    }
    hits
}

// ---------------------------------------------------------------------------
// The two #[test]s the gate runs.
// ---------------------------------------------------------------------------

#[test]
fn cargo_toml_does_not_depend_on_banned_crates() {
    let path = cargo_toml_path();
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("could not read {}: {e}", path.display()));

    let names = declared_dependency_names(&text);
    let violations: Vec<&str> = BANNED_CRATES
        .iter()
        .copied()
        .filter(|banned| names.iter().any(|n| n == banned))
        .collect();

    assert!(
        violations.is_empty(),
        "webfold-exad/AGENTS.md §2 bans {banned:?} from this crate's \
         Cargo.toml dependencies; found violation(s) {violations:?} in {} \
         (declared deps: {names:?})",
        path.display(),
        banned = BANNED_CRATES,
    );
}

/// Third layer: ask Cargo itself. The text scan above has to guess every way a
/// manifest can spell a dependency (renames, table forms, target tables); the
/// resolved graph has no such ambiguity, and it also catches a banned crate
/// that arrives transitively through an allowed one. Fails CLOSED: if
/// `cargo tree` cannot run, the guard fails rather than passing blind.
#[test]
fn resolved_dependency_graph_excludes_banned_crates() {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let out = std::process::Command::new(&cargo)
        .args([
            "tree",
            "-p",
            "webfold-exad",
            "-e",
            "normal,build,dev",
            "--prefix",
            "none",
            "--color",
            "never",
        ])
        .current_dir(crate_dir())
        .output()
        .unwrap_or_else(|e| panic!("guard could not run {cargo:?} tree: {e}"));
    assert!(
        out.status.success(),
        "guard could not resolve the dependency graph (failing closed): {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    let hits: Vec<&str> = text
        .lines()
        .filter(|l| {
            let name = l.split_whitespace().next().unwrap_or("");
            BANNED_CRATES.contains(&name)
        })
        .collect();
    assert!(
        hits.is_empty(),
        "webfold-exad/AGENTS.md §2 bans {BANNED_CRATES:?}; the resolved dependency \
         graph contains {hits:?}"
    );
}

#[test]
fn src_does_not_use_banned_crates() {
    let root = src_dir();
    assert!(
        root.is_dir(),
        "expected {} to be a directory (the crate's src/)",
        root.display()
    );

    let files = walk_rs_files(&root);
    assert!(
        !files.is_empty(),
        "no .rs files under {} — the guard expects at least src/lib.rs",
        root.display()
    );

    let mut all_violations: Vec<(PathBuf, &'static str)> = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file)
            .unwrap_or_else(|e| panic!("could not read {}: {e}", file.display()));
        for banned in banned_use_in_source(&text) {
            all_violations.push((file.clone(), banned));
        }
    }

    assert!(
        all_violations.is_empty(),
        "webfold-exad/AGENTS.md §2 bans `use serde_json` and `use reqwest` \
         from this crate's src/; found violation(s) {all_violations:?} \
         (scanned {} file(s) under {})",
        files.len(),
        root.display(),
    );
}
