//! Parity gate for the ported ghfind scorer.
//!
//! `tests/fixtures/gh_score_parity.json` holds 511 cases whose `expected`
//! values were produced by ghfind's own TypeScript scorer, run unmodified
//! under `node --experimental-strip-types`. This test re-scores every `input`
//! and asserts the Rust port reproduces each number exactly.
//!
//! This is the *only* thing that makes the port trustworthy. A scorer that
//! merely compiles proves nothing — the formula is a pile of tuned thresholds
//! where a single wrong constant shifts every downstream number by a fraction
//! and still looks plausible.
//!
//! Regenerate the fixture with `tests/fixtures/gen_gh_score_parity.mts` after
//! checking out ghfind. Never hand-edit the fixture: a diff there must come
//! from a deliberate formula change, and that change needs its own justification.
//!
//! Excluded: `native`. The scorer is pure — no fetch, no clock, no filesystem —
//! so it must stay reachable on the non-native target too.

use serde::Deserialize;
use webfold::gh::labels::Lang;
use webfold::gh::risk::render_flags;
use webfold::gh::{
    assess_risk, compare, has_social_only_dormant_signal, log_ratio, next_tier,
    round_half_even, score, spam_bot_score, star_engagement_multiplier, tier_for, RawMetrics,
    RiskFamily, Scoring,
};

const FIXTURE: &str = include_str!("fixtures/gh_score_parity.json");

#[derive(Deserialize)]
struct Fixture {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    input: serde_json::Value,
    expected: Expected,
}

#[derive(Deserialize)]
struct Expected {
    sub_scores: SubScoresExpected,
    base_score: f64,
    total_penalty: f64,
    final_score: f64,
    tier: String,
    red_flags: Vec<RedFlagExpected>,
    risk_score: f64,
    risk_level: String,
    risk_confidence: f64,
    risk_signals: Vec<SignalExpected>,
    spam_bot_score: f64,
}

#[derive(Deserialize, Debug)]
struct SubScoresExpected {
    account_maturity: f64,
    original_project_quality: f64,
    contribution_quality: f64,
    ecosystem_impact: f64,
    community_influence: f64,
    activity_authenticity: f64,
}

#[derive(Deserialize, Debug)]
struct RedFlagExpected {
    flag: String,
    penalty: f64,
}

#[derive(Deserialize)]
struct SignalExpected {
    flag: String,
    family: String,
    disposition: String,
    severity: f64,
    confidence: f64,
    penalty: f64,
}

fn label(case: &serde_json::Value) -> String {
    match case.get("__case").and_then(|v| v.as_str()) {
        Some(name) => format!("{name} ({})", case["username"].as_str().unwrap_or("?")),
        None => case["username"].as_str().unwrap_or("?").to_string(),
    }
}

/// Exact comparison. These are all values rounded to a fixed number of decimals
/// by the same half-to-even rule on both sides, so "exact" means identical
/// `f64` bit patterns in practice — a tolerance here would hide the very class
/// of bug the gate exists to catch.
fn assert_close(actual: f64, expected: f64, what: &str, case: &str) {
    assert!(
        actual == expected || (actual.is_nan() && expected.is_nan()),
        "{what} mismatch in {case}: rust={actual} upstream={expected}"
    );
}

fn as_scoring(got: &Scoring) -> SubScoresExpected {
    SubScoresExpected {
        account_maturity: got.sub_scores.account_maturity,
        original_project_quality: got.sub_scores.original_project_quality,
        contribution_quality: got.sub_scores.contribution_quality,
        ecosystem_impact: got.sub_scores.ecosystem_impact,
        community_influence: got.sub_scores.community_influence,
        activity_authenticity: got.sub_scores.activity_authenticity,
    }
}

#[test]
fn matches_upstream_typescript_scorer_on_511_cases() {
    let fixture: Fixture = serde_json::from_str(FIXTURE).expect("fixture parses");
    assert_eq!(fixture.cases.len(), 511, "fixture case count changed");

    let mut checked = 0usize;
    for case in &fixture.cases {
        let name = label(&case.input);
        let m: RawMetrics = serde_json::from_value(case.input.clone())
            .unwrap_or_else(|e| panic!("{name}: input does not deserialize: {e}"));
        let got = score(&m);
        let exp = &case.expected;

        let subs = as_scoring(&got);
        assert_close(subs.account_maturity, exp.sub_scores.account_maturity, "account_maturity", &name);
        assert_close(subs.original_project_quality, exp.sub_scores.original_project_quality, "original_project_quality", &name);
        assert_close(subs.contribution_quality, exp.sub_scores.contribution_quality, "contribution_quality", &name);
        assert_close(subs.ecosystem_impact, exp.sub_scores.ecosystem_impact, "ecosystem_impact", &name);
        assert_close(subs.community_influence, exp.sub_scores.community_influence, "community_influence", &name);
        assert_close(subs.activity_authenticity, exp.sub_scores.activity_authenticity, "activity_authenticity", &name);

        assert_close(got.base_score, exp.base_score, "base_score", &name);
        assert_close(got.total_penalty, exp.total_penalty, "total_penalty", &name);
        assert_close(got.final_score, exp.final_score, "final_score", &name);
        let got_tok = got.tier.upstream_token();
        let upstream = exp.tier.clone();
        assert_eq!(
            got_tok,
            exp.tier,
            "tier mismatch in {name}: rust={got_tok} upstream={upstream}"
        );

        let got_flags: Vec<RedFlagExpected> = got
            .red_flags
            .iter()
            .map(|f| RedFlagExpected { flag: f.flag.clone(), penalty: f.penalty })
            .collect();
        assert_eq!(
            got_flags.len(),
            exp.red_flags.len(),
            "red-flag count mismatch in {name}: rust={got_flags:?} upstream={:?}",
            exp.red_flags
        );
        for (g, e) in got_flags.iter().zip(exp.red_flags.iter()) {
            assert_eq!(g.flag, e.flag, "red-flag identity mismatch in {name}");
            assert_close(g.penalty, e.penalty, "red-flag penalty", &name);
        }

        assert_close(got.risk_assessment.risk_score, exp.risk_score, "risk_score", &name);
        assert_eq!(got.risk_assessment.level.as_str(), exp.risk_level, "risk_level mismatch in {name}");
        assert_close(got.risk_assessment.confidence, exp.risk_confidence, "risk_confidence", &name);

        assert_eq!(
            got.risk_assessment.signals.len(),
            exp.risk_signals.len(),
            "risk-signal count mismatch in {name}"
        );
        for (g, e) in got.risk_assessment.signals.iter().zip(exp.risk_signals.iter()) {
            assert_eq!(g.flag, e.flag, "signal identity mismatch in {name}");
            assert_eq!(g.family.as_str(), e.family, "signal family mismatch in {name}");
            let disp = match g.disposition {
                webfold::gh::Disposition::Penalty => "penalty",
                webfold::gh::Disposition::Note => "note",
            };
            assert_eq!(disp, e.disposition, "signal disposition mismatch in {name}/{}", g.flag);
            assert_close(g.severity, e.severity, "signal severity", &name);
            assert_close(g.confidence, e.confidence, "signal confidence", &name);
            assert_close(g.penalty, e.penalty, "signal penalty", &name);
        }

        assert_close(spam_bot_score(&m), exp.spam_bot_score, "spam_bot_score", &name);
        checked += 1;
    }
    assert_eq!(checked, 511);
}

/// The fixture must actually reach the interesting states, or it is decoration.
/// Every tier, every one of the twelve signals, and both branches of the
/// social-synergy rule have to appear — otherwise a future edit could silently
/// break an unexercised path.
#[test]
fn fixture_covers_every_tier_and_every_signal() {
    let fixture: Fixture = serde_json::from_str(FIXTURE).expect("fixture parses");

    let tiers: std::collections::BTreeSet<String> = fixture
        .cases
        .iter()
        .map(|c| c.expected.tier.clone())
        .collect();
    assert_eq!(tiers.len(), 5, "expected all five tiers, got {tiers:?}");
    // The wire contract upstream emits, preserved verbatim.
    assert!(tiers.contains("夯"));
    assert!(tiers.contains("拉完了"));

    let signals: std::collections::BTreeSet<&str> = fixture
        .cases
        .iter()
        .flat_map(|c| c.expected.risk_signals.iter())
        .map(|s| s.flag.as_str())
        .collect();
    assert_eq!(
        signals.len(),
        12,
        "expected all twelve signals raised, got {signals:?}"
    );

    let penalized: std::collections::BTreeSet<&str> = fixture
        .cases
        .iter()
        .flat_map(|c| c.expected.red_flags.iter())
        .map(|f| f.flag.as_str())
        .collect();
    // Five of the twelve can actually subtract: the seven footprint flags are
    // context-only by design and must never appear here.
    assert_eq!(
        penalized,
        [
            "follow_farming",
            "high_pr_rejection",
            "possible_star_inflation",
            "templated_pr_flooding",
            "trivial_pr_farming",
        ]
        .into_iter()
        .collect(),
        "penalizing-flag set changed"
    );
}

// ---------------------------------------------------------------------------
// Documented divergence from upstream.
//
// Upstream reads several metrics without a guard. `max_impact_repo_stars`
// reaching `logRatio` as `undefined` makes `Math.log10(NaN)` and poisons the
// whole score to NaN, which then serialises as `null`. The Rust port types
// these fields as `f64` (serde default 0.0), so an absent metric is *zero
// evidence* rather than a poison value.
//
// This is asserted, not assumed. It is the one place the port deliberately does
// not match upstream, and the reason is that NaN is not a score.
// ---------------------------------------------------------------------------

#[test]
fn absent_impact_metric_yields_a_score_not_a_nan() {
    // A snapshot that omits every optional impact field must still produce a score.
    let m: RawMetrics =
        serde_json::from_str(r#"{"username":"sparse","account_age_years":3.0}"#).expect("parses");
    let got = score(&m);
    assert!(
        got.final_score.is_finite(),
        "final_score must be finite for a sparse snapshot, got {}",
        got.final_score
    );
    assert!(got.sub_scores.ecosystem_impact.is_finite());
    // Zero impact evidence contributes no prestige, but depth still scores.
    assert_eq!(got.sub_scores.ecosystem_impact, 0.0);
}

// ---------------------------------------------------------------------------
// Numeric primitives the port depends on.
// ---------------------------------------------------------------------------

#[test]
fn round_half_even_matches_bankers_rounding() {
    // The case that motivated the helper: 17.25 must go to 17.2, not 17.3.
    assert_eq!(round_half_even(17.25, 1), 17.2);
    assert_eq!(round_half_even(17.35, 1), 17.4);
    assert_eq!(round_half_even(2.5, 0), 2.0);
    assert_eq!(round_half_even(3.5, 0), 4.0);
    assert_eq!(round_half_even(-2.5, 0), -2.0);
    assert_eq!(round_half_even(0.125, 2), 0.12);
}

#[test]
fn js_round_breaks_ties_toward_positive_infinity() {
    assert_eq!(webfold::gh::js_round(2.5), 3.0);
    assert_eq!(webfold::gh::js_round(-2.5), -2.0); // f64::round would give -3.0
    assert_eq!(webfold::gh::js_round(2.4), 2.0);
}

#[test]
fn js_min_max_propagate_nan_like_javascript() {
    // f64::min(NaN, 1.0) == 1.0 in Rust; Math.min(NaN, 1.0) is NaN in JS.
    assert!(webfold::gh::js_min(f64::NAN, 1.0).is_nan());
    assert!(webfold::gh::js_max(f64::NAN, 1.0).is_nan());
    assert_eq!(webfold::gh::js_min(3.0, 1.0), 1.0);
}

#[test]
fn log_ratio_saturates_at_one() {
    assert_eq!(log_ratio(0.0, 5000.0), 0.0);
    assert_eq!(log_ratio(-5.0, 5000.0), 0.0);
    assert_eq!(log_ratio(5000.0, 5000.0), 1.0);
    assert_eq!(log_ratio(90000.0, 5000.0), 1.0);
    assert!(log_ratio(100.0, 5000.0) > 0.0 && log_ratio(100.0, 5000.0) < 1.0);
}

#[test]
fn star_engagement_discount_applies_only_when_measured() {
    assert_eq!(star_engagement_multiplier(None), 1.0, "unmeasured must not penalize");
    assert_eq!(star_engagement_multiplier(Some(0.05)), 1.0);
    assert_eq!(star_engagement_multiplier(Some(0.03)), 0.85);
    assert_eq!(star_engagement_multiplier(Some(0.015)), 0.7);
    assert_eq!(star_engagement_multiplier(Some(0.001)), 0.5);
}

// ---------------------------------------------------------------------------
// The two rules that make the score mean something.
// ---------------------------------------------------------------------------

/// Neither social signal subtracts on its own. A big audience with no
/// engagement evidence, or a lopsided follow graph, is a *note* — there is no
/// time series here, only a single snapshot, so neither can be a finding alone.
#[test]
fn a_single_social_anomaly_never_costs_points() {
    let follow_only: RawMetrics = serde_json::from_str(
        r#"{"username":"a","account_age_years":6,"followers":50,"following":40000,
            "public_repos":20,"fetched_repo_count":20,"nonempty_original_repo_count":4,
            "total_stars":300,"max_stars":200}"#,
    )
    .unwrap();
    let risk = assess_risk(&follow_only);
    let social: Vec<_> = risk
        .risk_assessment
        .signals
        .iter()
        .filter(|s| s.family == RiskFamily::Social)
        .collect();
    assert_eq!(social.len(), 1, "expected exactly the follow_farming signal");
    assert_eq!(social[0].flag, "follow_farming");
    assert_eq!(risk.total_penalty, 0.0, "one social signal must not subtract");
}

/// With both present the pair costs something — that synergy is the whole point.
#[test]
fn paired_social_anomalies_do_subtract() {
    let both: RawMetrics = serde_json::from_str(
        r#"{"username":"b","account_age_years":6,"followers":100,"following":40000,
            "public_repos":40,"fetched_repo_count":40,"nonempty_original_repo_count":6,
            "total_stars":20000,"max_stars":18000,
            "top_repo_engagement_ratio":0.003,"star_inflation_suspect":true}"#,
    )
    .unwrap();
    let risk = assess_risk(&both);
    let social: Vec<_> = risk
        .risk_assessment
        .signals
        .iter()
        .filter(|s| s.family == RiskFamily::Social)
        .collect();
    assert_eq!(social.len(), 2, "both social signals should be raised");
    assert!(
        risk.total_penalty > 0.0,
        "the corroborated pair must actually cost points, got {}",
        risk.total_penalty
    );
}

/// Footprint flags describe a thin public footprint, which is not evidence of
/// misconduct. Seven of the twelve flags are footprint-only and must never
/// appear in the penalizing list.
#[test]
fn footprint_signals_never_subtract() {
    let thin: RawMetrics = serde_json::from_str(
        r#"{"username":"c","account_age_years":0.4,"public_repos":80,"fetched_repo_count":80,
            "fork_repo_count":78,"nonempty_original_repo_count":2,
            "empty_original_repo_count":60,"followers":1,"total_stars":0,"merged_pr_count":0}"#,
    )
    .unwrap();
    let got = score(&thin);
    assert!(
        got.red_flags.is_empty(),
        "footprint-only account must carry no red flags, got {:?}",
        got.red_flags
    );
    assert_eq!(got.total_penalty, 0.0);
    // …but the signals are still recorded, so a consumer can sort on them.
    assert!(got.risk_assessment.signals.len() >= 4, "footprint signals must still be reported");
}

#[test]
fn social_only_dormant_signal_caps_community_influence() {
    let dormant: RawMetrics = serde_json::from_str(
        r#"{"username":"d","followers":9000,"following":100,"last_year_contributions":0,
            "merged_pr_count":0,"total_stars":100,"max_stars":80,
            "best_original_repo_quality_score":0.3}"#,
    )
    .unwrap();
    assert!(has_social_only_dormant_signal(&dormant));
    let got = score(&dormant);
    assert!(
        got.sub_scores.community_influence <= 2.5,
        "a dormant account with a big audience must be capped, got {}",
        got.sub_scores.community_influence
    );
}

// ---------------------------------------------------------------------------
// Tiering and comparison.
// ---------------------------------------------------------------------------

#[test]
fn tiers_are_contiguous_and_exhaustive() {
    assert_eq!(tier_for(100.0).key(), "god");
    assert_eq!(tier_for(100.0).upstream_token(), "夯");
    assert_eq!(tier_for(90.0).key(), "god");
    assert_eq!(tier_for(89.9).key(), "elite");
    assert_eq!(tier_for(80.0).key(), "elite");
    assert_eq!(tier_for(79.9).key(), "solid");
    assert_eq!(tier_for(70.0).key(), "solid");
    assert_eq!(tier_for(69.9).key(), "npc");
    assert_eq!(tier_for(40.0).key(), "npc");
    assert_eq!(tier_for(39.9).key(), "trash");
    assert_eq!(tier_for(0.0).key(), "trash");
}

#[test]
fn next_tier_walks_upward_and_stops_at_the_top() {
    assert_eq!(next_tier(10.0).map(|(t, _)| t), Some(40.0));
    assert_eq!(next_tier(45.0).map(|(t, _)| t), Some(70.0));
    assert_eq!(next_tier(85.0).map(|(t, _)| t), Some(90.0));
    assert_eq!(next_tier(95.0), None, "already in the top tier");
}

#[test]
fn comparison_is_symmetric_and_signs_the_gap_correctly() {
    let strong = score(&RawMetrics { username: "strong".into(), account_age_years: 12.0, ..RawMetrics::default() });
    let weak = score(&RawMetrics::default());
    let ab = compare(&strong, &weak);
    let ba = compare(&weak, &strong);
    assert_eq!(ab.winner, Some("a"));
    assert_eq!(ba.winner, Some("b"));
    assert_eq!(ab.gap, -ba.gap, "gap must be antisymmetric");
    assert!(ab.gap > 0.0, "the older account should score higher");

    let tie_a = score(&RawMetrics::default());
    let tie_b = score(&RawMetrics::default());
    assert_eq!(compare(&tie_a, &tie_b).winner, None);
}

#[test]
fn scoring_is_deterministic() {
    let m: RawMetrics = serde_json::from_str(
        r#"{"username":"e","account_age_years":7,"contribution_years_active":5,
            "nonempty_original_repo_count":12,"total_stars":4000,"max_stars":1500,
            "best_original_repo_quality_score":0.8,"merged_pr_count":60,"total_pr_count":70,
            "issues_created":40,"impact_depth_raw":5,"max_impact_repo_stars":25000,
            "followers":900,"following":300,"last_year_contributions":1200,
            "activity_type_count":4,"days_since_last_activity":15,"bio":"hi"}"#,
    )
    .unwrap();
    let a = score(&m);
    for _ in 0..8 {
        let b = score(&m);
        assert_eq!(a.final_score.to_bits(), b.final_score.to_bits());
        assert_eq!(a.total_penalty.to_bits(), b.total_penalty.to_bits());
    }
}

#[test]
fn every_red_flag_has_a_label_in_both_languages() {
    for (key, zh, en) in webfold::gh::labels::all_labels() {
        assert!(!zh.is_empty(), "{key} missing a zh label");
        assert!(!en.is_empty(), "{key} missing an en label");
        assert_eq!(
            webfold::gh::labels::red_flag_label_owned(key, Lang::En),
            *en
        );
    }
    // An unknown flag degrades to a humanized key rather than panicking.
    assert_eq!(
        webfold::gh::labels::red_flag_label_owned("not_a_real_flag", Lang::En),
        "not a real flag"
    );
}

#[test]
fn red_flags_render_for_humans() {
    let m: RawMetrics = serde_json::from_str(
        r#"{"username":"f","recent_merged_pr_sample":40,"external_trivial_pr_count":35,
            "fetched_repo_count":10,"public_repos":10}"#,
    )
    .unwrap();
    let got = score(&m);
    assert!(!got.red_flags.is_empty(), "fixture should raise trivial_pr_farming");
    let text = render_flags(&got.red_flags, Lang::En);
    assert!(text.contains("trivial_pr_farming"), "key must stay greppable: {text}");
    assert!(text.contains("High volume of trivial pull requests"), "{text}");
}
