//! The self-host / SaaS boundary, asserted by the engine's own gate.
//!
//! `webfold` is the product. The SaaS is a *deployment* of it: a console, a billing
//! plane and a tenant resolver in front of an engine that already works on its own.
//! The written decision is `docs/SAAS-BOUNDARY.md`; this file is that decision's
//! enforcement.
//!
//! The failure mode of a split like this is not a bad first cut — it is slow erosion
//! in both directions, one convenient `use` at a time, usually by someone who only
//! wants the build green:
//!
//! * the **engine** grows a tenancy, billing or portal dependency. It stops being
//!   self-hostable, and the "self-host" story becomes a marketing claim.
//! * a **second copy** of a shared primitive appears — a second Standard Webhooks
//!   signer, a second destination policy. Two implementations of one wire contract
//!   drift, and then the two halves of the system stop interoperating.
//!
//! Both are slow, both are invisible in review, and both are cheap to make
//! impossible. So the boundary is a diff check, and this is that diff check. It is a
//! test rather than a script so it runs in the same gate as correctness and cannot be
//! skipped by anyone with build access.
//!
//! Each assertion fails loudly if the corresponding drift comes back. If a capability
//! genuinely belongs in the core, delete its assertion in the same commit that
//! explains why — do not leave it commented out.

use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn read(rel: &str) -> String {
    let path = repo_root().join(rel);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{} must be readable: {e}", path.display()))
}

/// Every file under `root` with the given extension, as (repo-relative path, text).
///
/// `target`, `.git` and `node_modules` are skipped: they are build output and
/// vendored trees, not source, and reading them would make the check slow and
/// non-deterministic.
fn files_with_extension(root: &str, ext: &str) -> Vec<(String, String)> {
    let base = repo_root();
    let mut out = Vec::new();
    let mut stack = vec![base.join(root)];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == "target" || name == ".git" || name == "node_modules" {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|x| x == ext) {
                let rel = path
                    .strip_prefix(&base)
                    .unwrap_or(path.as_path())
                    .to_string_lossy()
                    .to_string();
                if let Ok(text) = std::fs::read_to_string(&path) {
                    out.push((rel, text));
                }
            }
        }
    }
    out.sort();
    out
}

/// True for a path that is a test rather than a definition.
///
/// A test file may *mention* a type name or a wire header — this file mentions both —
/// so the scans below skip the test trees. A definition that lives in a test is not a
/// second implementation of anything.
fn is_test_path(rel: &str) -> bool {
    rel.starts_with("tests/")
        || rel.contains("/tests/")
        || rel.ends_with("_test.rs")
        || rel.ends_with("_tests.rs")
}

/// Package names forbidden in the resolved dependency graph. Binary names and
/// comments are not dependencies: the local `webfold-api` binary is allowed.
/// Resolve all features so optional or renamed dependencies cannot hide an edge.
const CONTROL_PLANE_CRATES: &[&str] = &[
    "webfold-saas-api",
    "saas-api",
    "webfold-api",
    "webfold-api",
    "hosting-runtime",
    "tasmanian-cloud",
    "openmeter",
    "stripe",
    "async-stripe",
    "meteroid",
];

#[test]
fn the_engine_does_not_depend_on_the_control_plane() {
    let output = std::process::Command::new(env!("CARGO"))
        .current_dir(repo_root())
        .args([
            "tree",
            // Not --offline: the graph is --target all, so cargo needs the
            // Windows/macOS-only crates too, and a runner cache need not have
            // every target's .crate file. --locked keeps the graph exact.
            "--locked",
            "--workspace",
            "--all-features",
            "--target",
            "all",
            "--edges",
            "normal,build,dev",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ])
        .output()
        .expect("cargo tree must be available after building the workspace");
    assert!(output.status.success(), "{output:?}");
    let graph = String::from_utf8(output.stdout).unwrap();
    let packages: Vec<&str> = graph
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert!(
        packages.len() > 1,
        "empty/truncated dependency graph: {graph}"
    );
    for &name in CONTROL_PLANE_CRATES {
        assert!(
            !packages.iter().any(|&package| {
                package == name
                    || package
                        .strip_prefix(name)
                        .is_some_and(|suffix| suffix.starts_with('-'))
            }),
            "resolved control-plane package family `{name}` in the engine graph: {graph}"
        );
    }
}

/// The markers that would mean a billing concern leaked into the engine.
///
/// The engine meters nothing and prices nothing. Usage events are produced by the
/// control plane from the requests it saw; the engine never learns a price, a
/// customer or an invoice.
const BILLING_MARKERS: &[&str] = &[
    "OPENMETER_URL",
    "OPENMETER_API_KEY",
    "OPENMETER_CREDITS_FEATURE",
    "STRIPE_API_KEY",
    "STRIPE_WEBHOOK_SECRET",
    "STRIPE_PRICE_IDS",
    "meteroid",
];

#[test]
fn the_engine_knows_nothing_about_billing() {
    let sources = files_with_extension("src", "rs");
    assert!(
        !sources.is_empty(),
        "no engine sources were read; the walk did not reach src/"
    );
    for (rel, text) in sources {
        for needle in BILLING_MARKERS {
            assert!(
                !text.contains(needle),
                "{rel} mentions `{needle}`. Billing belongs to the control plane; the \
                 engine must run with no billing configuration of any kind."
            );
        }
    }
}

#[test]
fn the_shared_primitives_are_not_duplicated() {
    // 1. The Standard Webhooks wire contract (`webhook-id`, `webhook-timestamp`,
    //    `webhook-signature: v1,<base64 HMAC-SHA256 of "{id}.{ts}.{body}">`) is
    //    implemented once, in `computer-audit`. That crate moved with the other
    //    computer-use crates to webfold-saas-api (`crates/computer/computer-audit`,
    //    Orca item 267), so the engine implements it nowhere. A signer appearing here
    //    would be a second wire contract, and a customer whose receiver verifies one
    //    will fail on the other.
    let owners: Vec<String> = files_with_extension(".", "rs")
        .into_iter()
        .filter(|(_, text)| text.contains("webhook-signature"))
        .map(|(rel, _)| rel)
        .filter(|rel| !is_test_path(rel) && !rel.starts_with("proof/"))
        .collect();
    assert!(
        owners.is_empty(),
        "{owners:?} implement the Standard Webhooks wire contract inside the engine. The one \
         implementation lives in webfold-saas-api `crates/computer/computer-audit`; depend on it \
         instead of copying it."
    );

    // 2. The destination policy (what a fetch is allowed to reach) is defined once,
    //    in the engine. A second classifier is a second answer to "is this address
    //    public", and the two answers will disagree about exactly the cases that
    //    matter (IPv4-mapped IPv6, CGNAT, benchmark space).
    let classifiers: Vec<String> = files_with_extension(".", "rs")
        .into_iter()
        .filter(|(_, text)| text.contains("enum DestinationClass"))
        .map(|(rel, _)| rel)
        .filter(|rel| !is_test_path(rel))
        .collect();
    assert_eq!(
        classifiers.len(),
        1,
        "the destination policy is defined more than once: {classifiers:?}. `src/crates/webfold-core/src/net_policy.rs` \
         is the engine's answer to 'may this fetch reach that address'; a second classifier \
         makes the answer depend on which crate you asked."
    );
    assert_eq!(classifiers[0], "src/crates/webfold-core/src/net_policy.rs");
}

#[test]
fn the_self_host_surface_is_still_declared() {
    let manifest = read("Cargo.toml");
    // The CLI and the MCP server are the self-host surfaces. If they are ever
    // renamed out of the build, "self-hostable" stops being a thing you can do.
    assert!(
        manifest.contains("name = \"webfold\"\npath = \"src/main.rs\""),
        "the `webfold` CLI binary is no longer declared in Cargo.toml"
    );
    assert!(
        manifest.contains("name = \"webfold-mcp\"\npath = \"src/bin/webfold_mcp.rs\""),
        "the `webfold-mcp` server binary is no longer declared in Cargo.toml"
    );
    assert!(
        repo_root().join("src/main.rs").exists(),
        "src/main.rs is gone; the self-host CLI has no entry point"
    );
    assert!(
        repo_root().join("src/bin/webfold_mcp.rs").exists(),
        "src/bin/webfold_mcp.rs is gone; the self-host MCP server has no entry point"
    );
}

/// The event plane is re-derived in Rust, not vendored.
///
/// Hookdeck's Outpost is the reference implementation of the MCP Events protocol (the
/// "webhook to AI inbox" contract) and it is Apache-2.0, so copying it would be legal.
/// It would still be wrong: a Go tree in the engine would bring a second wire
/// contract, a second destination policy and a second runtime with it, and the house
/// style is to lift the algorithm and re-derive it in our own types. See
/// `docs/EVENT-PLANE-UPSTREAM-REVIEW.md` for what is taken and what is not.
///
/// The scan covers the engine tree (`src/`, with `src/crates/` and `src/bin/`). `bench/` is
/// outside it: it holds the peer benchmark harnesses in several languages (Go adapters for
/// OpenSERP, Firecrawl and the lexbench chromedp runner, absorbed with the webfold-bench
/// repository), none of which is a build input or an event plane.
#[test]
fn the_engine_does_not_vendor_a_third_party_event_plane() {
    let go = files_with_extension("src", "go");
    assert!(
        go.is_empty(),
        "a Go source file appeared in the engine tree: {go:?}. The event plane is re-derived in \
         Rust; a vendored Go tree would carry a second wire contract and a second \
         destination policy into the build."
    );
    for dir in [
        "hookdeck",
        "outpost",
        "vendor/hookdeck",
        "vendor/outpost",
        "vendor/hookdeck",
    ] {
        assert!(
            !repo_root().join(dir).exists(),
            "{dir} is a vendored copy of a third-party event plane. Take the algorithm, \
             re-derive it in our own types."
        );
    }
}

#[test]
fn the_decision_is_written_down_in_the_repository() {
    let doc = read("docs/SAAS-BOUNDARY.md");
    assert!(
        doc.contains("self-host"),
        "docs/SAAS-BOUNDARY.md must state the self-host rule, not only its consequences"
    );
    assert!(
        doc.contains("saas-api"),
        "docs/SAAS-BOUNDARY.md must name the control-plane repository"
    );
    assert!(
        doc.contains("webhook-signature"),
        "docs/SAAS-BOUNDARY.md must name the one wire contract the event plane uses"
    );
    let upstream = read("docs/EVENT-PLANE-UPSTREAM-REVIEW.md");
    assert!(
        upstream.contains("MCP Events"),
        "docs/EVENT-PLANE-UPSTREAM-REVIEW.md must state the upstream protocol we take"
    );
    assert!(
        upstream.contains("take") && upstream.contains("drop"),
        "docs/EVENT-PLANE-UPSTREAM-REVIEW.md must say what we take and what we drop"
    );
}
