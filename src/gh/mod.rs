//! Deterministic developer-account scoring.
//!
//! Port of ghfind's scoring core (`src/lib/score.ts`, `src/lib/risk.ts`,
//! `src/lib/score-presentation.ts`, `config/risk-rules-v10.json`). The formula
//! is the single source of truth for the number; everything else is
//! presentation layered on top of it.
//!
//! Everything in this module is **pure**: a [`RawMetrics`] in, a [`Scoring`]
//! out. No clock, no network, no filesystem, no randomness. That is what makes
//! it testable and what makes the port verifiable against upstream's own
//! fixtures. The GitHub API client that *fills* a [`RawMetrics`] is deliberately
//! a separate concern and lives outside this module.

pub mod card;
pub mod labels;
pub mod risk;
pub mod quality;
pub mod rules;
pub mod score;

use serde::{Deserialize, Serialize};

pub use labels::red_flag_label;
pub use card::{card, mini_card, score_badge, score_response};
pub use risk::assess_risk;
pub use score::{compare, score, spam_bot_score, Comparison};

/// The bounded public snapshot a [`RawMetrics`] describes.
///
/// Every field that can be absent is an [`Option`], because "not measured" and
/// "measured as zero" are different signals to the rubric — a repo under 500
/// stars has no engagement ratio, which scores as *no penalty*, not as *zero
/// engagement*.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct RawMetrics {
    pub username: String,
    pub profile_url: Option<String>,
    pub avatar_url: Option<String>,
    pub name: Option<String>,
    pub bio: Option<String>,
    /// Writer context only — never a scoring signal.
    pub pronouns: Option<String>,
    pub company: Option<String>,
    pub account_age_years: f64,
    pub created_at: Option<String>,
    pub followers: f64,
    pub following: f64,
    pub public_repos: f64,
    pub fetched_repo_count: f64,
    pub original_repo_count: f64,
    pub nonempty_original_repo_count: f64,
    pub fork_repo_count: f64,
    pub empty_original_repo_count: f64,
    pub total_stars: f64,
    pub max_stars: f64,
    /// (watchers + issues ever + PRs ever) / stars for the top-starred original
    /// repo. Only measured at ≥500★; `None` = not measured (scored as no penalty).
    pub top_repo_engagement_ratio: Option<f64>,
    pub attributed_original_repo_count: Option<f64>,
    pub attributed_original_repo_stars: Option<f64>,
    pub attributed_original_repos: Option<Vec<String>>,
    pub best_original_repo_quality_score: Option<f64>,
    pub best_original_repo_quality_repo: Option<String>,
    pub top_starred_original_repo_quality_score: Option<f64>,
    pub top_starred_original_repo_quality_repo: Option<String>,
    pub merged_pr_count: f64,
    /// Closed PRs a repository-owned merge bot explicitly marked as landed.
    /// Intentionally separate from GitHub-native `merged_pr_count`.
    pub workflow_landed_pr_count: Option<f64>,
    pub total_pr_count: f64,
    pub issues_created: f64,
    pub last_year_contributions: f64,
    pub activity_type_count: f64,
    pub contribution_years_active: f64,
    pub days_since_last_activity: Option<f64>,
    pub recent_merged_pr_sample: f64,
    pub recent_trivial_pr_count: f64,
    pub recent_doc_like_pr_count: Option<f64>,
    pub recent_doc_like_pr_ratio: Option<f64>,
    pub recent_external_pr_sample: Option<f64>,
    pub recent_external_doc_like_pr_count: Option<f64>,
    pub recent_external_doc_like_pr_ratio: Option<f64>,
    pub external_trivial_pr_count: f64,
    pub max_impact_repo_stars: f64,
    /// 0..1 prestige signal after weighting the biggest contributed repos by
    /// landed work volume. `None` falls back to `max_impact_repo_stars`.
    pub impact_prestige_score: Option<f64>,
    pub impact_pr_count: f64,
    pub workflow_landed_impact_pr_count: Option<f64>,
    pub impact_depth_raw: f64,
    pub impact_quality_cap: Option<f64>,
    pub verified_impact_pr_count: Option<f64>,
    pub core_impact_pr_count: Option<f64>,
    pub doc_like_impact_pr_count: Option<f64>,
    pub unverified_impact_pr_count: Option<f64>,
    pub impact_repo_count: Option<f64>,
    pub impact_commit_count: Option<f64>,
    /// GitHub rejected the per-repository commit contribution graph for this
    /// account, so impact uses native merged PRs but cannot credit commit-only work.
    pub commit_contribution_aggregation_unavailable: Option<bool>,
    /// The quick collector omitted its bounded merged-PR aggregate; a durable
    /// paginated scan is required before this account is scored as complete history.
    pub merged_pr_contribution_aggregation_incomplete: Option<bool>,
    pub star_inflation_suspect: bool,
    pub closed_unmerged_pr_count: f64,
    pub maintainer_closed_unmerged_pr_count: Option<f64>,
    pub self_closed_external_pr_count: Option<f64>,
    pub self_closed_own_repo_pr_count: Option<f64>,
    pub unknown_closed_unmerged_pr_count: Option<f64>,
    pub pr_rejection_rate: f64,
    pub recent_pr_sample: f64,
    pub top_repo_pr_target: Option<String>,
    pub top_repo_pr_share: f64,
    pub templated_pr_ratio: f64,
    /// Set by the bounded collector **only after** verifying the top PR target is
    /// external. The same concentration inside the user's own repo is normal.
    pub pr_flood_suspect: bool,
}

/// The six sub-dimensions. They sum to 100 at [`SUBSCORE_MAX`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SubScores {
    pub account_maturity: f64,
    pub original_project_quality: f64,
    pub contribution_quality: f64,
    pub ecosystem_impact: f64,
    pub community_influence: f64,
    pub activity_authenticity: f64,
}

impl SubScores {
    pub fn total(&self) -> f64 {
        self.account_maturity
            + self.original_project_quality
            + self.contribution_quality
            + self.ecosystem_impact
            + self.community_influence
            + self.activity_authenticity
    }
}

/// Max points per sub-dimension. Sums to 100 — the single source for normalization.
pub const SUBSCORE_MAX: SubScores = SubScores {
    account_maturity: 10.0,
    original_project_quality: 18.0,
    contribution_quality: 27.0,
    ecosystem_impact: 20.0,
    community_influence: 8.0,
    activity_authenticity: 17.0,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    God,
    Elite,
    Solid,
    Npc,
    Trash,
}

impl Tier {
    /// The stable English slug (what the CLI prints and the API returns).
    pub fn key(self) -> &'static str {
        match self {
            Tier::God => "god",
            Tier::Elite => "elite",
            Tier::Solid => "solid",
            Tier::Npc => "npc",
            Tier::Trash => "trash",
        }
    }

    /// The upstream tier token, verbatim.
    ///
    /// ghfind emits these strings over its API and MCP surface, so they are part
    /// of the wire contract. Carrying both is deliberate: `key` is what a new
    /// consumer should switch on, `upstream_token` is what an existing one
    /// already has stored and what the parity gate asserts against.
    pub fn upstream_token(self) -> &'static str {
        match self {
            Tier::God => "夯",
            Tier::Elite => "顶级",
            Tier::Solid => "人上人",
            Tier::Npc => "NPC",
            Tier::Trash => "拉完了",
        }
    }

    /// The display label. Upstream ships a Chinese label; the English gloss is
    /// carried alongside it so a non-CJK consumer still gets something readable.
    pub fn label(self) -> &'static str {
        match self {
            Tier::God => "封神 · 殿堂级标杆",
            Tier::Elite => "顶级开发者 · 一线水准",
            Tier::Solid => "优质贡献者 · 值得信任",
            Tier::Npc => "普通账号 · 特征平庸存疑",
            Tier::Trash => "低价值 · 疑似刷量/AI 机器人",
        }
    }
}

/// Map a final score to its tier.
pub fn tier_for(final_score: f64) -> Tier {
    if final_score >= 90.0 {
        Tier::God
    } else if final_score >= 80.0 {
        Tier::Elite
    } else if final_score >= 70.0 {
        Tier::Solid
    } else if final_score >= 40.0 {
        Tier::Npc
    } else {
        Tier::Trash
    }
}

/// Ascending tier-promotion thresholds, kept in sync with [`tier_for`].
pub const TIER_THRESHOLDS: [(f64, Tier); 4] = [
    (40.0, Tier::Npc),
    (70.0, Tier::Solid),
    (80.0, Tier::Elite),
    (90.0, Tier::God),
];

/// The next tier a score can be promoted into, and the score line to reach it.
/// `None` once already in the top tier.
pub fn next_tier(final_score: f64) -> Option<(f64, Tier)> {
    TIER_THRESHOLDS
        .iter()
        .find(|(threshold, _)| final_score < *threshold)
        .copied()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskFamily {
    /// Context only — the public footprint of an account. **Never a penalty.**
    Footprint,
    Contribution,
    Social,
}

impl RiskFamily {
    pub fn as_str(self) -> &'static str {
        match self {
            RiskFamily::Footprint => "footprint",
            RiskFamily::Contribution => "contribution",
            RiskFamily::Social => "social",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    Penalty,
    Note,
}

/// A single risk signal: the flag, its severity/confidence, and the penalty the
/// family cap actually assigned to it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RiskSignal {
    pub flag: String,
    pub family: RiskFamily,
    pub disposition: Disposition,
    pub severity: f64,
    pub confidence: f64,
    pub penalty: f64,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_size: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threshold: Option<serde_json::Value>,
    pub observed: serde_json::Value,
    pub coverage: Coverage,
    pub window: String,
}

/// A flag that actually cost points — the flat list the leaderboard shows.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RedFlag {
    pub flag: String,
    pub penalty: f64,
    pub detail: String,
}

/// How much of the observable population the snapshot actually reached.
///
/// This is the honest bound on every number downstream: a penalty computed from
/// 6 repos is not the same claim as one computed from 200.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Coverage {
    pub repo: f64,
    pub merged_pr: f64,
    pub all_pr: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    None,
    Review,
    High,
}

impl RiskLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            RiskLevel::None => "none",
            RiskLevel::Review => "review",
            RiskLevel::High => "high",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RiskAssessment {
    pub version: String,
    pub risk_score: f64,
    pub level: RiskLevel,
    pub confidence: f64,
    pub applied_penalty: f64,
    pub signals: Vec<RiskSignal>,
    pub coverage: Coverage,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scoring {
    pub sub_scores: SubScores,
    pub base_score: f64,
    pub red_flags: Vec<RedFlag>,
    pub risk_assessment: RiskAssessment,
    pub total_penalty: f64,
    pub final_score: f64,
    pub tier: Tier,
    pub tier_label: String,
}

// ---------------------------------------------------------------------------
// JS numeric-compatibility shims.
//
// The upstream formula is TypeScript, and three of its primitives do not match
// their naive Rust equivalents. Getting these wrong silently shifts scores by
// fractions of a point at .x5 boundaries, so they are spelled out once here.
// ---------------------------------------------------------------------------

/// `Math.round` — ties go toward **positive** infinity. `f64::round` goes away
/// from zero, so it disagrees on every negative .5. Use this instead.
pub fn js_round(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    (x + 0.5).floor()
}

/// `Math.min` — propagates `NaN`. `f64::min` returns the non-`NaN` operand.
pub fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a < b {
        a
    } else {
        b
    }
}

/// `Math.max` — propagates `NaN`.
pub fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a > b {
        a
    } else {
        b
    }
}

/// `Number.isFinite` coerced to `f64` with a fallback.
pub fn finite(value: Option<f64>, fallback: f64) -> f64 {
    match value {
        Some(v) if v.is_finite() => v,
        _ => fallback,
    }
}

/// Coerce a required `f64` field to a finite number, substituting `0`.
pub fn f0(value: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

/// Round to `digits` decimals using round-half-to-even, exactly matching
/// Python's `round()` — so the port stays bit-for-bit in parity with the
/// canonical skill even when a sub-score lands on a `.x5` boundary (e.g. 17.25).
pub fn round_half_even(value: f64, digits: i32) -> f64 {
    let f = 10f64.powi(digits);
    let scaled = value * f;
    let floor = scaled.floor();
    let r = if (scaled - floor - 0.5).abs() < 1e-9 {
        if floor % 2.0 == 0.0 {
            floor
        } else {
            floor + 1.0
        }
    } else {
        js_round(scaled)
    };
    r / f
}

/// Clamp to `0..=1`, treating non-finite as `0`.
pub fn clamp01(value: f64) -> f64 {
    js_max(0.0, js_min(1.0, if value.is_finite() { value } else { 0.0 }))
}

/// Round to `digits` decimals, half-to-even.
pub fn rounded(value: f64, digits: i32) -> f64 {
    round_half_even(value, digits)
}

/// 0..1 scaled with a log curve: returns `1.0` when `value >= full_at`.
pub fn log_ratio(value: f64, full_at: f64) -> f64 {
    if value <= 0.0 {
        return 0.0;
    }
    js_min((value + 1.0).log10() / (full_at + 1.0).log10(), 1.0)
}

/// Clamp a score to `[0, 100]` and round to 2 decimals.
pub fn clamp_score(value: f64) -> f64 {
    round_half_even(js_max(0.0, js_min(value, 100.0)), 2)
}

/// Discount star points when the top-starred repo's community engagement
/// `(watchers + issues + PRs) / stars` says the stars are an audience, not a
/// community. Viral listicle / agent-skill repos run <1%; every measured
/// top-30 heavyweight flagship measured ≥5%. `None` = not measured → no penalty.
pub fn star_engagement_multiplier(ratio: Option<f64>) -> f64 {
    match ratio {
        None => 1.0,
        Some(r) if r >= 0.04 => 1.0,
        Some(r) if r >= 0.02 => 0.85,
        Some(r) if r >= 0.01 => 0.7,
        Some(_) => 0.5,
    }
}

/// Social data is high but the code footprint is dormant — a context signal
/// shared by the base scorer and the risk assessor.
pub fn has_social_only_dormant_signal(m: &RawMetrics) -> bool {
    let best_project_quality = m.best_original_repo_quality_score.unwrap_or(0.0);
    m.followers >= 500.0
        && m.last_year_contributions == 0.0
        && m.merged_pr_count == 0.0
        && m.impact_pr_count == 0.0
        && m.max_impact_repo_stars == 0.0
        && m.total_stars <= 300.0
        && best_project_quality < 0.85
}
