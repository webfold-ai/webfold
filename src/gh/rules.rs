//! The v10 risk rule table, transcribed from ghfind's `config/risk-rules-v10.json`.
//!
//! Kept as `const` rather than a runtime JSON read so the scorer stays a pure,
//! zero-dependency, deterministic function — the property that makes it
//! parity-testable against the upstream TypeScript.

/// Version tag stamped on every [`crate::gh::RiskAssessment`].
pub const VERSION: &str = "v10";

pub const CAP_TOTAL_PENALTY: f64 = 25.0;
pub const CAP_CONTRIBUTION: f64 = 16.0;
pub const CAP_SOCIAL: f64 = 9.0;

pub const SMOOTHING_EVENT_ADD: f64 = 1.0;
pub const SMOOTHING_SAMPLE_ADD: f64 = 2.0;
pub const FULL_SAMPLE: f64 = 40.0;
pub const MIN_CONTRIBUTION_SAMPLE: f64 = 20.0;
pub const MIN_REJECTION_DECISIONS: f64 = 20.0;
pub const MIN_FLOOD_SAMPLE: f64 = 20.0;

pub const TRIVIAL_RATE: f64 = 0.5;
pub const TRIVIAL_TRANSITION: f64 = 0.4;
pub const TEMPLATE_TARGET_SHARE: f64 = 0.6;
pub const TEMPLATE_TITLE_RATIO: f64 = 0.6;
pub const FOLLOW_MINIMUM: f64 = 1500.0;
pub const FOLLOW_RATIO: f64 = 0.2;
pub const STAR_MINIMUM: f64 = 500.0;
pub const STAR_ENGAGEMENT_RATIO: f64 = 0.02;
pub const REJECTION_WILSON_LOWER: f64 = 0.4;
pub const WILSON_Z: f64 = 1.96;

pub const REPOSITORY_LIMIT: f64 = 200.0;
pub const MERGED_PR_LIMIT: f64 = 50.0;
pub const ALL_PR_LIMIT: f64 = 30.0;

pub const RISK_REVIEW_MINIMUM: f64 = 20.0;
pub const RISK_HIGH_MINIMUM: f64 = 60.0;

/// The human-readable description of the bounded public snapshot every risk
/// signal is scoped to.
pub fn window() -> String {
    format!(
        "bounded public snapshot: up to {} repositories, up to {} merged PRs, \
         up to {} all-state PRs",
        REPOSITORY_LIMIT as i64, MERGED_PR_LIMIT as i64, ALL_PR_LIMIT as i64
    )
}
