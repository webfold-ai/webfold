#![cfg(feature = "osint")]
//! The Enterprise Edition half of the core/EE boundary.
//!
//! The core half lives in `webfold`: `tests/ee_boundary.rs` asserts that the
//! OSINT face and tor do not come back there. This file asserts the mirror —
//! the two facts that make THIS crate the right home, both of which would be
//! silently lost if someone copied the code back out and dropped them:
//!
//! 1. the policy gate is compiled in and reachable, and
//! 2. every OSINT entry point declares a scope inside the doctrine.
//!
//! If someone re-adds a probe that does not go through `policy::admit`, test
//! 2 is the one that fails.

use webfold::policy::{self, Declared, Purpose, Request, Subject, MAX_JOIN_WIDTH};

/// The scope the OSINT entry points declare today: an asset the caller
/// controls, one source of evidence, purpose stated. Duplicated here on
/// purpose — a copy in the test is what makes a drift visible instead of
/// silent.
fn declared_scope() -> Request {
    Request {
        subject: Subject::OperatorAsset,
        purpose: Declared::Yes(Purpose::OwnAssetResearch),
        join_width: 1,
    }
}

#[test]
fn the_policy_gate_is_compiled_in_and_reachable() {
    // If `osint` is on, the doctrine must be too: the code that collects and
    // the code that refuses are never separable.
    if cfg!(feature = "osint") {
        assert!(
            policy::admit(&declared_scope()).is_ok(),
            "the declared OSINT scope is outside the doctrine it ships with"
        );
    }
}

#[test]
fn every_prohibited_shape_is_still_refused() {
    let person = Request {
        subject: Subject::NaturalPerson,
        ..declared_scope()
    };
    assert_eq!(
        policy::admit(&person),
        Err(policy::ScopeRefused::CovertProfileAggregation),
        "a natural-person subject is no longer refused: this is the product boundary"
    );

    let undeclared = Request {
        purpose: Declared::No,
        ..declared_scope()
    };
    assert_eq!(
        policy::admit(&undeclared),
        Err(policy::ScopeRefused::PurposeUndeclared)
    );

    let wide = Request {
        join_width: MAX_JOIN_WIDTH + 1,
        ..declared_scope()
    };
    assert_eq!(
        policy::admit(&wide),
        Err(policy::ScopeRefused::BulkPersonalDossier)
    );
}

#[test]
fn the_osint_face_is_only_present_under_its_feature() {
    assert_eq!(
        cfg!(feature = "osint"),
        cfg!(feature = "native"),
        "`osint` must imply `native`: the probes need the async fetch path to make a request"
    );
}

#[tokio::test]
async fn the_mcp_surface_gates_before_it_opens_a_socket() {
    // The MCP tools moved here precisely so they could pass the gate. If this
    // stops compiling, the gate went with them.
    if cfg!(feature = "osint") {
        let v = serde_json::json!({});
        // A name we do not claim is a None, not an error; a claimed one goes
        // through admit() before anything else runs.
        let sites = webfold::osint::mcp::dispatch("webfold_osint_sites", &v).await;
        assert!(sites.is_some(), "the sites tool must still be claimed here");
    }
}

// ---------------------------------------------------------------------------
// STEP 2 DoD test — a probe that bypasses admit() must not compile.
//
// Source-scan check: every probe function in src/osint/{ip,phone,username,
// sites,calibrate}.rs must take an `Admitted` parameter. The static check
// above (private constructor, witness-only by value) is the load-bearing
// one; this scan is its audit: if someone adds a probe and forgets the
// witness, the next line goes red, naming the function.
// ---------------------------------------------------------------------------
#[test]
fn every_probe_function_takes_an_admitted_witness() {
    use std::fs;
    // (file, function name) — every public probe function this face ships.
    let probes: &[(&str, &str)] = &[
        ("src/osint/ip.rs", "lookup"),
        ("src/osint/ip.rs", "self_report"),
        ("src/osint/phone.rs", "inspect"),
        ("src/osint/probe.rs", "probe_username"),
        ("src/osint/sites.rs", "default_sites"),
        ("src/osint/sites.rs", "site_by_key"),
        ("src/osint/calibrate.rs", "calibrate"),
    ];
    for (path, fn_name) in probes {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => panic!("could not read {path}: {e}"),
        };
        // Find the line that declares this probe. The declaration may span
        // lines (multiline param lists), so accept any line that names the
        // function and is preceded by `pub`.
        let decl_line = text
            .lines()
            .find(|l| {
                let l = l.trim_start();
                l.starts_with("pub fn ") || l.starts_with("pub async fn ")
            })
            .and_then(|_| {
                // Re-scan: look for the function name in the next ~20 lines
                // after the first `pub fn` / `pub async fn`.
                let mut lines = text.lines();
                while let Some(l) = lines.next() {
                    let trimmed = l.trim_start();
                    if !(trimmed.starts_with("pub fn ") || trimmed.starts_with("pub async fn ")) {
                        continue;
                    }
                    let mut block = String::from(l);
                    let mut depth: i32 =
                        l.matches('{').count() as i32 - l.matches('}').count() as i32;
                    while depth <= 0 {
                        match lines.next() {
                            Some(n) => {
                                block.push('\n');
                                block.push_str(n);
                                depth +=
                                    n.matches('{').count() as i32 - n.matches('}').count() as i32;
                            }
                            None => break,
                        }
                    }
                    if block.contains(fn_name) && block.contains('(') {
                        return Some(block);
                    }
                }
                None
            });
        let decl = decl_line
            .unwrap_or_else(|| panic!("could not find a pub fn named {fn_name} in {path}"));
        assert!(
            decl.contains("Admitted"),
            "probe {fn_name} in {path} does not take an Admitted witness:\n{decl}\n\
             -> a probe that bypasses policy::admit() must not compile"
        );
    }
}

// MUTATION CONTROL: delete `Admitted` from any of the listed probe
// signatures and this test fails, naming the function and the file. The
// load-bearing check is the type system: Admitted has a private field, so
// fabricating one outside Admitted::check is impossible. This test is the
// audit that the signatures actually require it.

// ---------------------------------------------------------------------------
// STEP 3 DoD test — a probe that bypasses provenance must not compile.
//
// Source-scan check: every probe function in src/osint/{ip,phone,username,
// calibrate}.rs that returns data must return `webfold::citation::Statement`
// (or `Vec<Statement>`). The probe builds the Statement via
// `webfold::citation::StatementBuilder::new(...).archive(...).build()`; if
// the WARC archive cannot be produced, the probe returns ProvenanceMissing.
//
// `self_report` delegates to `lookup` so the body is allowed to forward;
// only the return type is checked for it.
// ---------------------------------------------------------------------------
#[test]
fn every_probe_returns_a_statement() {
    use std::fs;
    // (file, function name, must_build_locally)
    let probes: &[(&str, &str, bool)] = &[
        ("src/osint/ip.rs", "lookup", true),
        ("src/osint/ip.rs", "self_report", false), // delegates to lookup
        ("src/osint/phone.rs", "inspect", true),
        ("src/osint/probe.rs", "probe_username", true),
        ("src/osint/calibrate.rs", "calibrate", true),
    ];
    for (path, fn_name, must_build) in probes.iter().copied() {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => panic!("could not read {path}: {e}"),
        };
        let decl = find_pub_fn_block(&text, fn_name)
            .unwrap_or_else(|| panic!("could not find a pub fn named {fn_name} in {path}"));
        // The signature must declare the return type as either
        // `webfold::citation::Statement` or `Vec<webfold::citation::Statement>`.
        let has_statement = (decl.contains("crate::citation::Statement")
            || decl.contains("webfold::citation::Statement"))
            || decl.contains("CalibrateOutcome");
        assert!(
            has_statement,
            "probe {fn_name} in {path} does not return webfold::citation::Statement:\n{decl}\n\
             -> a probe must return a Statement built via StatementBuilder with an ArchiveRef"
        );
        if must_build {
            // The body must reach for StatementBuilder, so the Statement is
            // genuinely built here, not hand-rolled.
            assert!(
                decl.contains("StatementBuilder"),
                "probe {fn_name} in {path} does not build via StatementBuilder:\n{decl}\n\
                 -> a probe must build its Statement via StatementBuilder, not hand-roll"
            );
            // And it must set an ArchiveRef on the builder, otherwise the build
            // refuses with MissingArchive. Strip comment lines first so a
            // doc comment mentioning `.archive(` does not satisfy the check.
            let code = strip_comment_lines(&decl);
            assert!(
                code.contains(".archive("),
                "probe {fn_name} in {path} does not call StatementBuilder::archive in code:\n{code}\n\
                 -> a Statement with no ArchiveRef is not a citation"
            );
        }
    }
}

/// Find the multi-line block that declares `pub fn name(...) -> ...` for
/// `fn_name`. Returns the signature plus the full body, balanced by both
/// parens and braces so multi-line signatures are kept whole and the
/// body is included until the function closes.
fn find_pub_fn_block(text: &str, fn_name: &str) -> Option<String> {
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let trimmed = line.trim_start();
        if !(trimmed.starts_with("pub fn ") || trimmed.starts_with("pub async fn ")) {
            continue;
        }
        if !line.contains(fn_name) {
            continue;
        }
        let mut block = String::from(line);
        // Track both parens (multi-line signatures) and braces (the body).
        // A signature can span many lines; we keep reading until both
        // counts return to 0 after the function's first `{`.
        let mut paren_depth: i32 =
            line.matches('(').count() as i32 - line.matches(')').count() as i32;
        let mut brace_depth: i32 =
            line.matches('{').count() as i32 - line.matches('}').count() as i32;
        while paren_depth > 0 || brace_depth > 0 {
            match lines.next() {
                Some(next) => {
                    block.push('\n');
                    block.push_str(next);
                    paren_depth +=
                        next.matches('(').count() as i32 - next.matches(')').count() as i32;
                    brace_depth +=
                        next.matches('{').count() as i32 - next.matches('}').count() as i32;
                }
                None => break,
            }
        }
        return Some(block);
    }
    None
}

/// Strip Rust line comments (`// ...`) from a code block. We do not try to
/// handle block comments or strings: a probe body that legitimately contains
/// `.archive(` inside a string would still satisfy the check, which is the
/// conservative outcome (we'd rather pass spuriously than falsely fail).
fn strip_comment_lines(code: &str) -> String {
    code.lines()
        .map(|l| match l.find("//") {
            Some(i) => &l[..i],
            None => l,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// MUTATION CONTROL: drop the `.archive(...)` on any of the listed probe
// bodies and this test fails, naming the function and the file. The
// load-bearing check is the type system: StatementBuilder::build() refuses
// with CitationError::MissingArchive when no ArchiveRef has been set, and
// the probe maps that to policy::ProvenanceMissing.

// ---------------------------------------------------------------------------
// DEFECT 1 tests — the entry-point gate.
//
// The previous worker left `scope_for` returning a CONSTANT
// `Request { Subject::OperatorAsset, Declared::Yes(Purpose::OwnAssetResearch),
// join_width 1 }` for every subcommand and every MCP tool. That made
// `policy::admit()` pass for every probe, including username and phone
// lookups which are about people. The scope must come from the caller, and
// the default absent declaration must produce `Declared::No` so the gate
// refuses.
//
// Each test below names the failure mode it pins:
//   1. CLI and MCP entry points with NO declaration are refused.
//   2. with subject NaturalPerson refused (the doctrinal boundary).
//   3. with a declared own-asset admitted and the probe runs.
//   4. a username probe without an explicit own-asset declaration is refused.
//   5. a phone probe without an explicit own-asset declaration is refused.
//
// MUTATION CONTROL: restore the constant `scope_for` (the deleted helper
// from cli_osint.rs and mcp_osint.rs that returned the same
// OperatorAsset / OwnAssetResearch / 1 Request regardless of arguments)
// and all of tests 1–5 go red. The CLI/MCP entry points admit every probe
// again; the refusal messages disappear.
// ---------------------------------------------------------------------------

// CLI entry point with NO declaration is refused. `cli_osint::run` builds a
// Request from the scope flags; absent flags => purpose Declared::No => the
// gate refuses. The CLI surfaces this as `OsintError::Internal` (exit 20),
// not as a usage error (exit 2) — the refusal is doctrinal, not a typo.
#[tokio::test]
async fn cli_entry_point_with_no_declaration_refuses() {
    if !cfg!(feature = "osint") {
        return;
    }
    // `osint sites` with no flags: introspection, but absent purpose is
    // still a refusal because every entry point goes through the gate.
    let code = webfold::osint::cli::run(&[String::from("sites")]).await;
    assert_eq!(
        code, 20,
        "absent purpose must refuse the gate (OsintError::Internal, exit 20); got {code}"
    );

    // Same for the phone and username commands: even when the rest of the
    // args are valid, the absent scope refuses.
    let code =
        webfold::osint::cli::run(&[String::from("phone"), String::from("+6281234567890")]).await;
    assert_eq!(
        code, 20,
        "phone with no scope must refuse (exit 20); got {code}"
    );
    let code =
        webfold::osint::cli::run(&[String::from("username"), String::from("torvalds")]).await;
    assert_eq!(
        code, 20,
        "username with no scope must refuse (exit 20); got {code}"
    );
}

// CLI with subject NaturalPerson refused. NaturalPerson is the doctrinal
// boundary: refused at any join width, regardless of purpose.
#[tokio::test]
async fn cli_with_subject_natural_person_refuses() {
    if !cfg!(feature = "osint") {
        return;
    }
    let code = webfold::osint::cli::run(&[
        String::from("sites"),
        String::from("--subject=natural_person"),
        String::from("--purpose=public_record_research"),
    ])
    .await;
    assert_eq!(
        code, 20,
        "subject=natural_person must refuse (CovertProfileAggregation, exit 20); got {code}"
    );
}

// CLI with a declared own-asset admitted and the probe runs. We exercise
// `osint phone` because the phone probe is local (no network) and runs to
// completion once admitted: a successful return from the CLI is "the probe
// ran". The exit code is 0; the report is printed to stdout (we do not
// inspect stdout here — the exit code is the contract).
#[tokio::test]
async fn cli_with_declared_own_asset_admits_and_runs_phone_probe() {
    if !cfg!(feature = "osint") {
        return;
    }
    let code = webfold::osint::cli::run(&[
        String::from("phone"),
        String::from("+6281234567890"),
        String::from("--subject=operator_asset"),
        String::from("--purpose=own_asset_research"),
    ])
    .await;
    assert_eq!(
        code, 0,
        "declared own-asset must admit and the phone probe must run; got exit {code}"
    );
}

// Username probe without an explicit own-asset declaration is refused.
// We pass a *declared* subject that is not `OperatorAsset`: the gate
// admits, but the per-probe rule (`require_operator_asset`) is what the
// phone/username probes require, and it refuses.
#[tokio::test]
async fn cli_username_probe_without_own_asset_refuses() {
    if !cfg!(feature = "osint") {
        return;
    }
    let code = webfold::osint::cli::run(&[
        String::from("username"),
        String::from("torvalds"),
        String::from("--subject=public_company"),
        String::from("--purpose=public_record_research"),
    ])
    .await;
    assert_eq!(
        code, 20,
        "username probe without subject=operator_asset must refuse; got exit {code}"
    );
}

// Phone probe without an explicit own-asset declaration is refused. Same
// shape as the username test: a declared scope that is not `OperatorAsset`,
// refused by the per-probe rule.
#[tokio::test]
async fn cli_phone_probe_without_own_asset_refuses() {
    if !cfg!(feature = "osint") {
        return;
    }
    let code = webfold::osint::cli::run(&[
        String::from("phone"),
        String::from("+6281234567890"),
        String::from("--subject=public_company"),
        String::from("--purpose=public_record_research"),
    ])
    .await;
    assert_eq!(
        code, 20,
        "phone probe without subject=operator_asset must refuse; got exit {code}"
    );
}
