//! E3 runtime extension decision: the capability manifest for recipe 457, the
//! remaining unresolved shells and the browser/adapter surface they exercise.
//!
//! Grade: `tested` for the manifest/evidence consistency checks below. The browser
//! capabilities the manifest cites carry their own committed suites and are not
//! re-run here; this task launches no browser and makes no fresh rendering claim.
//! The recipe-457 fixture is the saved frozen input plus the saved later browser
//! observation, checked structurally. A throwaway copy of the manifest with one
//! declared capability removed must turn these checks red via
//! `WEBFOLD_CAPABILITY_MANIFEST`; the default path is the repo artifact.
//!
//! Run: cargo test --locked --offline --test capability_manifest_review

#![cfg(feature = "native")]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const MANIFEST: &str = "docs/runtime-capability-manifest.json";
const ACCEPTANCE_REPORT: &str =
    "tests/fixtures/review/repairs/recovery-native-trace/cumulative-native-final/report.json";
const CENSUS: &str = "tests/fixtures/review/repairs/empty-wave6/visibility/frozen47-census.json";
const RECIPE_457_INPUT: &str = "tests/fixtures/review/live-pages/static/page-457/input.html";
// The manifest records where the frozen input was captured; the bytes are checked in at
// RECIPE_457_INPUT.
const RECIPE_457_RECORDED: &str = "benchmarks/review/live-pages/static/page-457/input.html";
const RECIPE_457_LATER: &str =
    "tests/fixtures/review/repairs/empty-fresh1/root/late/0457/rendered.html";

fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn read(path: &str) -> String {
    let full = repo(path);
    std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("read {}: {e}", full.display()))
}

fn manifest() -> serde_json::Value {
    let path = std::env::var("WEBFOLD_CAPABILITY_MANIFEST").unwrap_or_else(|_| MANIFEST.into());
    let raw = read(&path);
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("parse {path}: {e}"))
}

fn array<'a>(v: &'a serde_json::Value, key: &str) -> &'a Vec<serde_json::Value> {
    v[key]
        .as_array()
        .unwrap_or_else(|| panic!("{key} must be an array"))
}

fn string<'a>(v: &'a serde_json::Value, key: &str) -> &'a str {
    v[key]
        .as_str()
        .unwrap_or_else(|| panic!("{key} must be a string"))
}

fn strings(v: &serde_json::Value, key: &str) -> BTreeSet<String> {
    array(v, key)
        .iter()
        .map(|item| {
            item.as_str()
                .unwrap_or_else(|| panic!("{key} entries must be strings"))
                .to_string()
        })
        .collect()
}

fn ids(rows: &[serde_json::Value]) -> BTreeSet<String> {
    rows.iter().map(|row| case_id(row).to_string()).collect()
}

/// The case id is a string in the acceptance report and an integer in the census.
fn case_id(v: &serde_json::Value) -> String {
    match &v["id"] {
        serde_json::Value::String(s) => s.clone(),
        other => other
            .as_u64()
            .map(|n| n.to_string())
            .unwrap_or_else(|| panic!("id must be a string or integer")),
    }
}

fn is_some_and_nonempty(v: &serde_json::Value, key: &str) -> bool {
    v[key].as_str().is_some_and(|s| !s.trim().is_empty())
}

fn capability<'a>(m: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    array(m, "capabilities")
        .iter()
        .find(|row| string(row, "id") == id)
        .unwrap_or_else(|| panic!("capability row {id} is not declared"))
}

fn statuses(m: &serde_json::Value) -> BTreeMap<String, String> {
    array(m, "capabilities")
        .iter()
        .map(|row| {
            (
                string(row, "id").to_string(),
                string(row, "status").to_string(),
            )
        })
        .collect()
}

fn case_row<'a>(m: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    array(m, "cases")
        .iter()
        .find(|row| case_id(row) == id)
        .unwrap_or_else(|| panic!("case row {id} is not declared"))
}

#[test]
fn capability_manifest_declares_typed_status_rows() {
    let m = manifest();
    assert_eq!(
        string(&m, "schema"),
        "webfold.runtime-capability-manifest.v1"
    );
    assert_eq!(string(&m, "task"), "E3");
    let scope = &m["scope"];
    let allowed = strings(scope, "status_vocabulary");
    assert_eq!(
        allowed,
        ["available", "partial", "missing", "refused"]
            .into_iter()
            .map(str::to_string)
            .collect()
    );

    let rows = array(&m, "capabilities");
    assert!(rows.len() >= 12, "capability surface must be enumerated");
    assert_eq!(ids(rows).len(), rows.len(), "capability ids must be unique");
    for row in rows {
        let id = string(row, "id");
        let status = string(row, "status");
        assert!(allowed.contains(status), "{id}: unknown status {status:?}");
        match status {
            "available" | "partial" => {
                let evidence = &row["evidence"];
                let kind = string(evidence, "kind");
                assert!(
                    kind == "source" || kind == "test",
                    "{id}: evidence kind {kind:?} must be source or test"
                );
                let path = string(evidence, "path");
                assert!(
                    repo(path).is_file(),
                    "{id}: evidence path {path} does not resolve"
                );
                let body = read(path);
                if kind == "test" {
                    let name = string(evidence, "name");
                    assert!(
                        body.contains(name),
                        "{id}: named test {name} is not present in {path}"
                    );
                } else if let Some(symbol) = evidence["symbol"].as_str() {
                    assert!(
                        body.contains(symbol),
                        "{id}: evidence symbol {symbol:?} is not present in {path}"
                    );
                }
                assert!(
                    is_some_and_nonempty(row, "note"),
                    "{id}: a declared capability needs its observed effect"
                );
                if status == "partial" {
                    assert!(
                        is_some_and_nonempty(row, "blocker") && is_some_and_nonempty(row, "next"),
                        "{id}: a partial capability needs its gap and next step"
                    );
                }
            }
            "missing" => {
                assert!(
                    is_some_and_nonempty(row, "blocker") && is_some_and_nonempty(row, "next"),
                    "{id}: a missing capability needs its blocker and next step"
                );
                let path = string(&row["evidence"], "path");
                assert!(
                    repo(path).is_file(),
                    "{id}: evidence path {path} does not resolve"
                );
            }
            "refused" => {
                assert!(
                    is_some_and_nonempty(row, "policy"),
                    "{id}: a policy refusal needs its policy"
                );
            }
            other => panic!("{id}: unexpected status {other}"),
        }
    }
}

#[test]
fn capability_manifest_case_rows_resolve_every_required_capability() {
    let m = manifest();
    let declared = ids(array(&m, "capabilities"));
    let status = statuses(&m);
    let cases = array(&m, "cases");
    assert_eq!(ids(cases).len(), cases.len(), "case ids must be unique");
    assert_eq!(
        cases.len(),
        m["scope"]["manifest_case_count"].as_u64().unwrap() as usize,
        "declared case count must match the case rows"
    );
    for case in cases {
        let id = case_id(case);
        let required = strings(case, "required");
        assert!(
            !required.is_empty(),
            "{id}: an unresolved case must name what it needs"
        );
        let mut expected: BTreeSet<String> = BTreeSet::new();
        for capability_id in &required {
            assert!(
                declared.contains(capability_id),
                "{id}: required capability {capability_id} is not declared in the manifest"
            );
            if status[capability_id] != "available" {
                expected.insert(capability_id.clone());
            }
        }
        let blocking = strings(case, "blocking");
        assert_eq!(
            blocking, expected,
            "{id}: blocking rows must be exactly the required, non-available capabilities"
        );
    }
}

#[test]
fn capability_manifest_recipe_457_fixture_requires_external_script_capability() {
    let m = manifest();
    let recipe = case_row(&m, "457");
    assert_eq!(string(recipe, "class"), "client_shell");
    assert_eq!(string(recipe, "status"), "unavailable");
    let frozen = &recipe["frozen_source"];
    assert_eq!(string(frozen, "path"), RECIPE_457_RECORDED);
    let input = read(RECIPE_457_INPUT);
    assert_eq!(
        input.len(),
        frozen["bytes"].as_u64().unwrap() as usize,
        "the frozen recipe input must match its recorded byte count"
    );
    assert!(
        string(frozen, "sha256").len() == 64,
        "the frozen recipe input must carry its recorded digest"
    );
    assert!(
        input.contains("__NEXT_DATA__"),
        "the recipe shell must be the recorded Next.js shell"
    );
    let external_scripts = input.match_indices("<script").count();
    assert!(
        external_scripts > 50,
        "the recipe shell must carry its external script fleet, observed {external_scripts}"
    );
    assert!(
        !input.contains("Ingredients:") && !input.contains("1 medium slice of watermelon"),
        "the requested recipe body is absent from the frozen input, so the shell needs execution"
    );

    let later = read(RECIPE_457_LATER);
    assert!(
        later.contains("1 medium slice of watermelon") && later.contains("Preparation:"),
        "the saved later browser observation must contain the contracted recipe body"
    );

    let required = strings(recipe, "required");
    assert!(
        required.contains("runtime.browser.external_scripts"),
        "recipe 457 must require the external-script capability"
    );
    assert_eq!(
        string(capability(&m, "runtime.browser.external_scripts"), "status"),
        "available",
        "the external-script capability must be declared on the browser surface"
    );
    assert!(
        recipe["blocking"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty()),
        "recipe 457 must remain blocked on a named non-available capability"
    );
}

#[test]
fn capability_manifest_unresolved_cases_match_the_acceptance_report() {
    let m = manifest();
    let report: serde_json::Value = serde_json::from_str(&read(ACCEPTANCE_REPORT)).unwrap();
    let report_rows = array(&report, "cases");
    assert_eq!(report_rows.len(), 47, "the fixed original 47 denominator");
    let by_id: BTreeMap<String, &serde_json::Value> = report_rows
        .iter()
        .map(|r| (string(r, "id").to_string(), r))
        .collect();
    let unresolved = report_rows
        .iter()
        .filter(|r| string(r, "status") != "verified_requested_content")
        .count();
    assert_eq!(
        unresolved as u64,
        m["scope"]["unresolved_in_report"].as_u64().unwrap(),
        "the manifest scope must state the report's unresolved count"
    );
    let census: serde_json::Value = serde_json::from_str(&read(CENSUS)).unwrap();
    let census_rows = array(&census, "cases");
    let census_class: BTreeMap<String, String> = census_rows
        .iter()
        .map(|r| {
            (
                case_id(r),
                string(
                    &r["frozen_original"]["source_availability"],
                    "classification",
                )
                .to_string(),
            )
        })
        .collect();

    for case in array(&m, "cases") {
        let id = case_id(case);
        let row = by_id
            .get(id.as_str())
            .unwrap_or_else(|| panic!("{id}: manifest case is not in the acceptance report"));
        assert_ne!(
            string(row, "status"),
            "verified_requested_content",
            "{id}: a verified case must not stay in the extension manifest"
        );
        assert_eq!(
            string(case, "status"),
            string(row, "status"),
            "{id}: manifest status must match the acceptance report"
        );
        assert_eq!(
            census_class.get(id.as_str()).map(String::as_str),
            Some(string(case, "class")),
            "{id}: manifest class must match the frozen-source census"
        );
    }
    let excluded = m["scope"]["excluded_cases"]
        .as_object()
        .unwrap_or_else(|| panic!("scope.excluded_cases must be an object"));
    assert_eq!(
        excluded.len(),
        unresolved - array(&m, "cases").len(),
        "every unresolved case not in the manifest must be excluded by name"
    );
    for (id, reason) in excluded {
        let row = by_id
            .get(id)
            .unwrap_or_else(|| panic!("excluded case {id} is not in the report"));
        assert_ne!(
            string(row, "status"),
            "verified_requested_content",
            "excluded case {id} must still be unresolved"
        );
        assert!(
            reason.as_str().is_some_and(|s| s.trim().len() > 20),
            "excluded case {id} needs its recorded reason"
        );
    }
}

#[test]
fn capability_manifest_names_missing_row_coordinator_browser_render_capability() {
    let m = manifest();
    let row = capability(&m, "coordinator.browser_render_capability");
    assert_eq!(string(row, "status"), "missing");
    assert!(
        string(row, "blocker").contains("RuntimeCapability")
            && string(row, "blocker").contains("external script"),
        "the blocker must name the coordinator enum and the unexecuted external scripts"
    );
    for id in [
        "37", "58", "111", "155", "224", "257", "457", "468", "506", "536",
    ] {
        assert!(
            strings(case_row(&m, id), "required").contains("coordinator.browser_render_capability"),
            "render shell {id} must require the coordinator browser-render capability"
        );
    }
}

#[test]
fn capability_manifest_names_missing_row_coordinator_rendered_target_acceptance() {
    let m = manifest();
    let row = capability(&m, "coordinator.rendered_target_acceptance");
    assert_eq!(string(row, "status"), "partial");
    assert!(
        string(row, "blocker").contains("readiness")
            && string(row, "blocker").contains("acceptance"),
        "the partial blocker must name the missing rendered acceptance binding"
    );
    for id in ["457", "567", "614", "617", "651", "943", "953"] {
        assert!(
            strings(case_row(&m, id), "required")
                .contains("coordinator.rendered_target_acceptance"),
            "render shell {id} must require target-fact acceptance"
        );
    }
}

#[test]
fn capability_manifest_policy_refusals_stay_user_gated() {
    let m = manifest();
    for (id, policy) in [
        ("challenge.resolution", "challenge"),
        ("session.authentication", "sign-in"),
    ] {
        let row = capability(&m, id);
        assert_eq!(string(row, "status"), "refused", "{id} must stay refused");
        assert!(
            string(row, "policy").contains(policy),
            "{id}: policy text must state the gate"
        );
    }
    for case in array(&m, "cases") {
        let id = case_id(case);
        let required = strings(case, "required");
        if required.contains("challenge.resolution") {
            assert_eq!(string(case, "class"), "challenge", "{id}: challenge class");
        }
        if required.contains("session.authentication") {
            assert!(
                matches!(string(case, "class"), "authentication_shell" | "redirect"),
                "{id}: authentication class"
            );
        }
    }
}
