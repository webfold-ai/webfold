//! Offline tests of the diagnostics group: the shared harness, the registry against
//! `config::categories()`, the contract that nothing passes on absent data, and the shared helpers.
//! The audits themselves are tested in `tests_bytes.rs` and `tests_rest.rs`.

use super::AUDITS;
use crate::lighthouse::artifacts::{Artifacts, NetworkRequest, ResourceType};
use crate::lighthouse::config;
use crate::lighthouse::lantern::Metrics;
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode, Settings};
use crate::seo_audit::SiteInputs;

use super::shared::{compressed_size, missing, named_gap, redirect_chain, scaled, Kind};

/// Runs the audit `id` with the given facts.
pub(super) fn run_with(
    id: &str,
    artifacts: &Artifacts,
    metrics: &Metrics,
    settings: &Settings,
) -> AuditResult {
    let inputs = SiteInputs::default();
    let cx = AuditCx {
        artifacts,
        settings,
        metrics,
        inputs: &inputs,
        findings: &[],
    };
    let def = AUDITS
        .iter()
        .find(|d| d.id == id)
        .expect("the audit is registered");
    (def.run)(&cx)
}

/// Runs the audit `id` with default metrics and settings.
pub(super) fn run(id: &str, artifacts: &Artifacts) -> AuditResult {
    run_with(id, artifacts, &Metrics::default(), &Settings::default())
}

/// Artifacts of a page at `https://example.com/` with the given edits.
pub(super) fn page(edit: impl FnOnce(&mut Artifacts)) -> Artifacts {
    let mut artifacts = Artifacts::default();
    artifacts.url.requested_url = "https://example.com/".to_string();
    artifacts.url.main_document_url = "https://example.com/".to_string();
    artifacts.url.final_displayed_url = "https://example.com/".to_string();
    artifacts.host_user_agent = "Mozilla/5.0 (webfold)".to_string();
    edit(&mut artifacts);
    artifacts
}

/// A network request for `url` of the given type, transfer and decoded sizes, first party.
pub(super) fn request(
    url: &str,
    resource_type: ResourceType,
    transfer: u64,
    size: u64,
) -> NetworkRequest {
    NetworkRequest {
        url: url.to_string(),
        resource_type,
        status: 200,
        transfer_size: transfer,
        resource_size: size,
        first_party: true,
        ..NetworkRequest::default()
    }
}

/// The result's table rows, or 0 when it has no table.
pub(super) fn rows(result: &AuditResult) -> usize {
    result
        .details
        .as_ref()
        .and_then(|d| d["items"].as_array().map(Vec::len))
        .unwrap_or(0)
}

/// The audits that show a screenshot. They are informative because `Artifacts` has none yet.
const SCREENSHOT_AUDITS: &[&str] = &["final-screenshot", "screenshot-thumbnails"];

#[test]
fn audit_ids_are_unique() {
    let mut seen = std::collections::BTreeSet::new();
    for def in AUDITS {
        assert!(seen.insert(def.id), "{} is registered twice", def.id);
    }
}

/// The performance audit refs that are neither a metric (the metrics group owns those) nor an
/// insight (the insights group owns those).
#[test]
fn every_performance_ref_of_this_group_is_registered_once() {
    const METRIC_OWNED: &[&str] = &[
        "first-contentful-paint",
        "largest-contentful-paint",
        "speed-index",
        "total-blocking-time",
        "cumulative-layout-shift",
        "interaction-to-next-paint",
        "interactive",
        "max-potential-fid",
        "metrics",
    ];
    let refs = config::categories()
        .iter()
        .find(|c| c.id == "performance")
        .expect("the performance category exists")
        .audit_refs;
    let ours: Vec<&str> = refs
        .iter()
        .map(|r| r.id)
        .filter(|id| !METRIC_OWNED.contains(id) && !id.ends_with("-insight"))
        .collect();
    assert_eq!(
        ours.len(),
        24,
        "the group owns 24 performance refs: {ours:?}"
    );
    for id in &ours {
        let count = AUDITS.iter().filter(|d| d.id == *id).count();
        assert_eq!(count, 1, "{id} must be registered exactly once");
    }
    for def in AUDITS {
        assert!(
            ours.contains(&def.id),
            "{} is registered here but is not one of this group's refs",
            def.id
        );
    }
}

/// Every audit of the group, with the whole gather failed, reports an error that says so: nothing
/// passes on absent data. The screenshot audits are informative, as they always are.
#[test]
fn a_failed_gather_is_an_error_never_a_pass() {
    let artifacts = page(|a| a.error = Some("the page did not load".to_string()));
    for def in AUDITS {
        let result = run(def.id, &artifacts);
        if SCREENSHOT_AUDITS.contains(&def.id) {
            assert_eq!(
                result.score_display_mode,
                ScoreDisplayMode::Informative,
                "{}",
                def.id
            );
            continue;
        }
        assert_eq!(
            result.score_display_mode,
            ScoreDisplayMode::Error,
            "{}",
            def.id
        );
        assert!(
            result
                .error_message
                .as_deref()
                .is_some_and(|m| m.contains("not gathered")),
            "{}: {:?}",
            def.id,
            result.error_message
        );
    }
}

#[test]
fn a_named_gap_with_an_empty_list_is_an_error() {
    let artifacts = page(|a| {
        a.gaps
            .push("Stylesheets: the engine reported none".to_string())
    });
    let result = run("unminified-css", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
    assert!(result
        .error_message
        .unwrap_or_default()
        .contains("Stylesheets"));
}

#[test]
fn an_empty_list_that_no_gap_names_is_real_data() {
    // No stylesheets and no gap: nothing to minify, so the audit passes.
    let result = run("unminified-css", &page(|_| {}));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::MetricSavings);
    assert_eq!(result.score, Some(1.0));
}

#[test]
fn missing_matches_names_regardless_of_case_and_separators() {
    let artifacts = page(|a| a.gaps.push("BFCacheFailures: not collected".to_string()));
    assert!(missing(&artifacts, true, &["bf_cache"]).is_some());
    assert!(missing(&artifacts, true, &["bf-cache"]).is_some());
    assert!(missing(&artifacts, false, &["bf_cache"]).is_none());
    assert!(named_gap(&artifacts, &["scripts"]).is_none());
}

#[test]
fn redirect_chain_follows_destinations_once() {
    let mut first = request("https://example.com/", ResourceType::Document, 100, 100);
    first.redirect_destination = Some(1);
    let mut second = request("https://example.com/b", ResourceType::Document, 100, 100);
    second.redirect_destination = Some(0);
    let requests = vec![first, second];
    // The second request points back at the first: the chain stops instead of looping.
    assert_eq!(redirect_chain(&requests, 0), vec![0, 1]);
    assert_eq!(redirect_chain(&requests, 1), vec![1, 0]);
}

#[test]
fn transfer_estimates_use_the_request_then_the_typical_ratio() {
    // A stylesheet's own request: its transfer size.
    let sheet = request(
        "https://example.com/a.css",
        ResourceType::Stylesheet,
        300,
        1000,
    );
    assert_eq!(compressed_size(Some(&sheet), 1000, Kind::Stylesheet), 1000);
    // No request: the typical ratio for stylesheets is 0.2.
    assert_eq!(compressed_size(None, 1000, Kind::Stylesheet), 200);
    // No request, script: 0.33.
    assert_eq!(compressed_size(None, 1000, Kind::Script), 330);
    // A script inside a gzipped document: the body is the transfer size, so the ratio is 500/1000
    // and 400 bytes of script compress to 200.
    let mut document = request("https://example.com/", ResourceType::Document, 500, 1000);
    document.response_headers = vec![("Content-Encoding".to_string(), "gzip".to_string())];
    assert_eq!(compressed_size(Some(&document), 400, Kind::Script), 200);
}

#[test]
fn scaled_rounds_half_up_and_never_goes_negative() {
    assert_eq!(scaled(5, 0.5), 3);
    assert_eq!(scaled(4, 0.5), 2);
    assert_eq!(scaled(10, -0.5), 0);
}
