//! The core/EE boundary, asserted by the core's own gate.
//!
//! The OSINT face moved to `Ptyktos/webfold-ee` (where the collection doctrine
//! lives in the same crate as the code that collects, so it can actually gate
//! it), and tor lives in the opt-in `webfold-integrations` package.
//!
//! The failure mode of a split like this is not a bad first cut — it is slow
//! erosion back into the core, one convenient `use` at a time, usually by
//! someone who only wants the build green. So the boundary is a diff check,
//! and this is that diff check. It is a test rather than a script so it runs
//! in the same gate as correctness and cannot be skipped by anyone with build
//! access.
//!
//! Each assertion fails loudly if the corresponding code comes back. If a
//! capability genuinely belongs in the core, delete its assertion in the same
//! commit that explains why — do not leave it commented out.

use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn exists(rel: &str) -> bool {
    repo_root().join(rel).exists()
}

fn manifest() -> String {
    std::fs::read_to_string(repo_root().join("Cargo.toml")).expect("Cargo.toml is readable")
}

fn integrations_manifest() -> String {
    std::fs::read_to_string(repo_root().join("integrations/Cargo.toml"))
        .expect("integrations/Cargo.toml is readable")
}

fn lib_rs() -> String {
    std::fs::read_to_string(repo_root().join("src/lib.rs")).expect("src/lib.rs is readable")
}

fn all_core_sources() -> String {
    // One read of the source tree for the name checks. Cheap, and it means a
    // re-export under any module path is caught, not just the one we think of.
    let mut out = String::new();
    let mut stack = vec![repo_root().join("src")];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                if let Ok(s) = std::fs::read_to_string(&p) {
                    out.push_str(&s);
                }
            }
        }
    }
    out
}

#[test]
fn the_osint_face_is_not_in_the_core() {
    for path in [
        "src/osint",
        "src/osint.rs",
        "src/cli/osint.rs",
        "tests/osint_faces.rs",
    ] {
        assert!(
            !exists(path),
            "{path} is back in the core. The OSINT face belongs to Ptyktos/webfold-ee: the \
             collection doctrine (src/policy.rs) can only gate a tool that lives in the same \
             crate. Delete this assertion in the same commit if that changes."
        );
    }
    let src = all_core_sources();
    assert!(
        !src.contains("osint"),
        "core sources mention `osint` again — an OSINT module, tool or re-export is back."
    );
}

#[test]
fn tor_is_only_in_the_opt_in_integrations_package() {
    let m = manifest();
    assert!(
        !m.contains("\ntor = [") && !m.contains("dep:arti-client"),
        "the root crate carries tor again. Tor belongs in the opt-in integrations package."
    );
    let i = integrations_manifest();
    assert!(
        i.contains("tor = ["),
        "integrations no longer declares the tor feature; tor transport has gone missing."
    );
    // Opt-in means opt-in: a default build of integrations must not pull the
    // tor_proto graph.
    assert!(
        !i.contains("default = [\"tor\""),
        "integrations made tor a DEFAULT feature; it must stay opt-in."
    );
}

#[test]
fn the_core_does_not_depend_on_webfold_ee() {
    // The edge runs one way: webfold-ee -> webfold. A dependency the other
    // way is a cargo cycle, and it would pull GPL copyleft back into the core
    // through the Enterprise Edition crate.
    assert!(
        !manifest().contains("webfold-ee"),
        "the core manifest references webfold-ee; the dependency must run one way only."
    );
}

#[test]
fn the_capabilities_that_stay_are_still_declared() {
    // The mirror of the tests above: an extraction that accidentally took the
    // scanner or the sandbox with it is the same error in the other
    // direction. scan, scan-raw, sandbox and headless/cdp are core
    // capabilities and stay in the open crate.
    let lib = lib_rs();
    assert!(
        lib.contains("pub mod scan;"),
        "scan left the core. It is a network planner, not an enterprise feature."
    );
    assert!(
        lib.contains("pub mod sandbox;"),
        "sandbox left the core. It is what makes untrusted content safe; gating it is backwards."
    );
    assert!(
        lib.contains("pub mod cdp;"),
        "cdp/headless left the core. Ordinary browser acquisition is needed by everything."
    );
}

/// Every capability that needs authority — raw sockets, the Landlock
/// sandbox, tor — must be reachable ONLY through the feature that names it.
/// The boundary test above proves the OSINT face stayed out; this proves the
/// capabilities that stayed in did not quietly become default.
#[test]
fn every_privileged_capability_is_reachable_only_through_its_feature() {
    let lib = lib_rs();
    for (gate, decl) in [
        ("#[cfg(feature = \"sandbox\")]", "pub mod sandbox;"),
        ("#[cfg(feature = \"scan\")]", "pub mod scan;"),
    ] {
        let pair = format!("{gate}\n{decl}");
        assert!(
            lib.contains(&pair),
            "`{decl}` is not declared directly behind `{gate}`. An ungated module \
             declaration makes the capability reachable from a default build."
        );
    }

    // The raw socket path is the one that needs CAP_NET_RAW. It must sit
    // behind `scan-raw`, never behind `scan` alone and never ungated.
    let scan = std::fs::read_to_string(repo_root().join("src/scan/mod.rs"))
        .expect("src/scan/mod.rs is readable");
    assert!(
        scan.contains("#[cfg(all(feature = \"scan-raw\", unix))]"),
        "the raw socket path lost its scan-raw gate."
    );
    assert!(
        !scan.contains("#[cfg(feature = \"scan-raw\")]"),
        "the raw socket path was widened to a bare `cfg(feature = \"scan-raw\")`; it is \
         unix-only (raw sockets are) and the narrowing is deliberate."
    );

    // Nothing privileged may ride in on the default feature list.
    let m = manifest();
    let default_line = m
        .lines()
        .find(|l| l.trim_start().starts_with("default = ["))
        .expect("Cargo.toml declares a default feature list");
    for privileged in ["sandbox", "scan", "scan-raw", "tor", "ee"] {
        assert!(
            !default_line.contains(&format!("\"{privileged}\"")),
            "`{privileged}` joined the default feature list. A default build must not \
             compile a privileged capability in."
        );
    }
}

/// The compile-side half of the same claim: this test binary is built with the
/// repository's default features, so if any privileged gate were ever added to
/// them these cfgs would be true and the assertion would fail at compile-of-truth
/// rather than only by reading a manifest.
#[test]
fn a_default_build_compiles_no_privileged_capability() {
    // Bound through locals rather than asserted as bare constants: the claim
    // under test IS a compile-time constant, and clippy is right that a bare
    // `assert!(true)` is not an assertion. The cfg is the evidence; the local
    // is the shape that keeps it in a gate.
    let sandbox_on = cfg!(feature = "sandbox");
    let scan_on = cfg!(feature = "scan");
    let raw_on = cfg!(feature = "scan-raw");
    let native_on = cfg!(feature = "native");
    assert!(
        !sandbox_on,
        "the sandbox is compiled into this default-feature test binary."
    );
    assert!(
        !scan_on && !raw_on,
        "the scanner or its raw socket path is compiled into this default-feature \
         test binary."
    );
    assert!(native_on, "default features do not include native");
}
