//! The v10 risk assessment — the penalty half of the scorer.
//!
//! Port of ghfind's `src/lib/risk.ts`. Two properties are load-bearing and are
//! preserved exactly:
//!
//! 1. **Footprint signals never subtract.** Seven of the twelve flags describe a
//!    thin public footprint (mostly forks, no original work, dormant), which is
//!    not evidence of misconduct. They carry a severity so a consumer can sort
//!    on them, and a `penalty` of 0 always.
//! 2. **Penalties are capped per family, then in total.** Individual signals are
//!    scaled down proportionally to fit a family budget, so adding a thirteenth
//!    weak signal cannot push a total past the cap.
//!
//! Two further signals (`follow_farming`, `possible_star_inflation`) only score
//! when *both* are present — one social anomaly alone is not a finding.

use serde_json::{json, Value};

use super::labels::{red_flag_label_owned, Lang};
use super::rules::*;
use super::*;

/// A signal plus the *pre-cap* raw penalty it proposed. The cap is applied
/// across the whole family afterwards, so `raw` is the intent and
/// `signal.penalty` is the settled cost.
struct Candidate {
    signal: RiskSignal,
    raw: f64,
}

pub struct RiskOutcome {
    pub risk_assessment: RiskAssessment,
    pub risk_notes: Vec<RiskSignal>,
    pub red_flags: Vec<RedFlag>,
    pub total_penalty: f64,
}

/// How much of the observable population the snapshot actually reached.
pub fn coverage_for(m: &RawMetrics) -> Coverage {
    let fetched_repos = js_max(0.0, f0(m.fetched_repo_count));
    let public_repos = js_max(1.0, f0(m.public_repos));
    let merged_sample = js_max(0.0, f0(m.recent_merged_pr_sample));
    let merged_total = js_max(
        1.0,
        js_min(f0(m.merged_pr_count), MERGED_PR_LIMIT),
    );
    let all_sample = js_max(0.0, f0(m.recent_pr_sample));
    let all_total = js_max(1.0, js_min(f0(m.total_pr_count), ALL_PR_LIMIT));
    Coverage {
        repo: rounded(clamp01(fetched_repos / public_repos), 4),
        merged_pr: rounded(clamp01(merged_sample / merged_total), 4),
        all_pr: rounded(clamp01(all_sample / all_total), 4),
    }
}

fn sample_factor(sample: f64) -> f64 {
    js_min(1.0, js_max(0.0, sample) / FULL_SAMPLE)
}

/// Laplace-smoothed event rate: `(events + add) / (sample + add2)`.
pub fn smoothed_rate(events: f64, sample: f64) -> f64 {
    let n = js_max(0.0, f0(sample));
    let x = js_max(0.0, js_min(n, f0(events)));
    (x + SMOOTHING_EVENT_ADD) / (n + SMOOTHING_SAMPLE_ADD)
}

/// 95% Wilson lower bound for a binomial proportion.
///
/// Used instead of a raw rate because a 1-of-2 rejection rate is 50% and means
/// nothing; the Wilson bound collapses it, and only a real sample survives.
pub fn wilson_lower(rejected: f64, decided: f64) -> f64 {
    let n = js_max(0.0, f0(decided));
    if n <= 0.0 {
        return 0.0;
    }
    let x = js_max(0.0, js_min(n, f0(rejected)));
    let p = x / n;
    let z2 = WILSON_Z * WILSON_Z;
    let denominator = 1.0 + z2 / n;
    let numerator = p + z2 / (2.0 * n) - WILSON_Z * ((p * (1.0 - p) / n) + z2 / (4.0 * n * n)).sqrt();
    clamp01(numerator / denominator)
}

#[allow(clippy::too_many_arguments)]
fn candidate(
    m: &RawMetrics,
    flag: &str,
    family: RiskFamily,
    raw: f64,
    severity: f64,
    confidence: f64,
    detail: &str,
    observed: Value,
    sample_size: Option<f64>,
    threshold: Option<Value>,
) -> Candidate {
    Candidate {
        raw: js_max(0.0, f0(raw)),
        signal: RiskSignal {
            flag: flag.to_string(),
            family,
            disposition: Disposition::Note,
            severity: rounded(clamp01(severity), 4),
            confidence: rounded(clamp01(confidence), 4),
            penalty: 0.0,
            detail: detail.to_string(),
            sample_size,
            threshold,
            observed,
            coverage: coverage_for(m),
            window: window(),
        },
    }
}

fn add_footprint_note(
    m: &RawMetrics,
    result: &mut Vec<Candidate>,
    flag: &str,
    detail: &str,
    observed: Value,
    severity: f64,
) {
    let coverage = coverage_for(m);
    let confidence =
        0.4 * coverage.repo + 0.4 * coverage.merged_pr + 0.2 * coverage.all_pr;
    result.push(candidate(
        m,
        flag,
        RiskFamily::Footprint,
        0.0,
        severity,
        confidence,
        detail,
        observed,
        Some(f0(m.fetched_repo_count)),
        None,
    ));
}

/// Scale a family's proposing candidates down to fit `cap`, assigning the
/// settled penalty back onto each signal.
///
/// The last candidate absorbs the rounding remainder so the family total is
/// exactly `target` — otherwise `rounded(raw * factor)` accumulating three times
/// can drift a hundredth under the cap.
fn apply_family_cap(candidates: &mut [Candidate], family: RiskFamily, cap: f64) -> f64 {
    let mut total_raw = 0.0;
    let mut count = 0usize;
    for item in candidates.iter() {
        if item.signal.family == family && item.raw > 0.0 {
            total_raw += item.raw;
            count += 1;
        }
    }
    if total_raw <= 0.0 {
        return 0.0;
    }
    let target = rounded(js_min(cap, total_raw), 2);
    let factor = target / total_raw;
    let mut assigned = 0.0;
    let mut seen = 0usize;
    for item in candidates.iter_mut() {
        if item.signal.family != family || item.raw <= 0.0 {
            continue;
        }
        seen += 1;
        let penalty = if seen == count {
            rounded(js_max(0.0, target - assigned), 2)
        } else {
            rounded(item.raw * factor, 2)
        };
        item.signal.penalty = penalty;
        item.signal.disposition = if penalty > 0.0 {
            Disposition::Penalty
        } else {
            Disposition::Note
        };
        assigned = rounded(assigned + penalty, 2);
    }
    assigned
}

/// Public v10 risk assessment. It never reads or changes the six base dimensions.
pub fn assess_risk(m: &RawMetrics) -> RiskOutcome {
    let mut candidates: Vec<Candidate> = Vec::new();
    let coverage = coverage_for(m);
    let coverage_confidence = 0.4 * coverage.repo + 0.4 * coverage.merged_pr + 0.2 * coverage.all_pr;
    let fetched = js_max(1.0, f0(m.fetched_repo_count));

    // --- Footprint: context only, never a penalty. ----------------------------
    if m.account_age_years < 1.0 && m.public_repos > 30.0 {
        add_footprint_note(
            m,
            &mut candidates,
            "new_account_mass_repos",
            "新账号公开仓库较多，说明采集到的足迹可能来自批量建仓；这本身不等于作弊。",
            json!({ "account_age_years": m.account_age_years, "public_repos": m.public_repos }),
            0.5,
        );
    }
    if m.fork_repo_count / fetched > 0.7 && m.nonempty_original_repo_count <= 2.0 {
        add_footprint_note(
            m,
            &mut candidates,
            "mostly_forks",
            "公开仓库以 Fork 为主，原创足迹有限；这本身不等于作弊。",
            json!({
                "fork_repo_count": m.fork_repo_count,
                "fetched_repo_count": fetched,
                "nonempty_original_repo_count": m.nonempty_original_repo_count,
            }),
            0.5,
        );
    }
    if m.nonempty_original_repo_count == 0.0 {
        add_footprint_note(
            m,
            &mut candidates,
            "no_original_work",
            "当前公开采集范围内没有非空原创仓库；这只代表足迹有限，不代表作弊。",
            json!({ "nonempty_original_repo_count": m.nonempty_original_repo_count }),
            0.7,
        );
    }
    if m.empty_original_repo_count >= 5.0 && m.empty_original_repo_count / fetched > 0.5 {
        add_footprint_note(
            m,
            &mut candidates,
            "mostly_empty_repos",
            "公开原创仓库中空仓库占比较高；这只作为足迹提示，不扣分。",
            json!({
                "empty_original_repo_count": m.empty_original_repo_count,
                "fetched_repo_count": fetched,
            }),
            0.5,
        );
    }
    if m.bio.is_none() && m.followers < 3.0 && m.total_stars == 0.0 && m.merged_pr_count < 2.0 {
        add_footprint_note(
            m,
            &mut candidates,
            "ghost_profile",
            "个人资料和公开项目足迹都很少，当前数据不足以判断行为真实性。",
            json!({
                "has_bio": false,
                "followers": m.followers,
                "total_stars": m.total_stars,
                "merged_pr_count": m.merged_pr_count,
            }),
            0.6,
        );
    }
    if m.contribution_years_active <= 1.0
        && m.account_age_years > 2.0
        && m.days_since_last_activity.unwrap_or(999.0) > 365.0
    {
        add_footprint_note(
            m,
            &mut candidates,
            "burst_then_dormant",
            "活动集中在较短时期且近期长期不活跃；这是时间覆盖提示，不扣分。",
            json!({
                "contribution_years_active": m.contribution_years_active,
                "account_age_years": m.account_age_years,
                "days_since_last_activity": m.days_since_last_activity,
            }),
            0.5,
        );
    }
    if has_social_only_dormant_signal(m) {
        add_footprint_note(
            m,
            &mut candidates,
            "social_only_dormant_profile",
            "社交关注度与当前公开代码足迹不匹配；这是待解释现象，不扣分。",
            json!({
                "followers": m.followers,
                "last_year_contributions": m.last_year_contributions,
                "merged_pr_count": m.merged_pr_count,
                "total_stars": m.total_stars,
            }),
            0.5,
        );
    }

    // --- trivial_pr_farming ---------------------------------------------------
    let merged_sample = js_max(0.0, f0(m.recent_merged_pr_sample));
    let external_trivial = js_max(0.0, f0(m.external_trivial_pr_count));
    let trivial_rate = smoothed_rate(external_trivial, merged_sample);
    let trivial_severity =
        clamp01((trivial_rate - TRIVIAL_RATE) / TRIVIAL_TRANSITION) * sample_factor(merged_sample);
    let trivial_observed =
        merged_sample > 0.0 && external_trivial > 0.0 && external_trivial / merged_sample > 0.3;
    let trivial_raw = if merged_sample >= MIN_CONTRIBUTION_SAMPLE && trivial_rate > TRIVIAL_RATE {
        8.0 * clamp01((trivial_rate - TRIVIAL_RATE) / TRIVIAL_TRANSITION) * sample_factor(merged_sample)
    } else {
        0.0
    };
    if trivial_observed {
        let detail = if merged_sample < MIN_CONTRIBUTION_SAMPLE {
            "外部热门仓库中的低实质 PR 比例偏高，但合并样本不足 20 个，仅作风险提示。"
        } else {
            "外部热门仓库中的低实质 PR 比例达到量化阈值；仅统计他人仓库，不惩罚正常自提 PR。"
        };
        candidates.push(candidate(
            m,
            "trivial_pr_farming",
            RiskFamily::Contribution,
            trivial_raw,
            trivial_severity,
            coverage_confidence * js_max(sample_factor(merged_sample), 0.25),
            detail,
            json!({
                "external_trivial_pr_count": external_trivial,
                "merged_pr_sample": merged_sample,
                "smoothed_rate": rounded(trivial_rate, 4),
            }),
            Some(merged_sample),
            Some(json!({
                "minimum_sample": MIN_CONTRIBUTION_SAMPLE,
                "smoothed_rate": TRIVIAL_RATE,
            })),
        ));
    }

    // --- high_pr_rejection ----------------------------------------------------
    let rejected = match m.maintainer_closed_unmerged_pr_count {
        None => 0.0,
        Some(v) => js_max(0.0, f0(v)),
    };
    let decided = js_max(0.0, f0(m.merged_pr_count)) + rejected;
    let rejection_measured = m.maintainer_closed_unmerged_pr_count.is_some();
    let rejection_lower = if rejection_measured { wilson_lower(rejected, decided) } else { 0.0 };
    let rejection_rate = if decided > 0.0 { rejected / decided } else { 0.0 };
    let rejection_severity = clamp01((rejection_lower - REJECTION_WILSON_LOWER) / REJECTION_WILSON_LOWER)
        * sample_factor(decided);
    let rejection_raw =
        if rejection_measured && decided >= MIN_REJECTION_DECISIONS && rejection_lower >= REJECTION_WILSON_LOWER
        {
            4.0 * clamp01((rejection_lower - REJECTION_WILSON_LOWER) / REJECTION_WILSON_LOWER)
        } else {
            0.0
        };
    if rejection_measured && decided > 0.0 && rejection_rate >= REJECTION_WILSON_LOWER {
        let detail = if decided < MIN_REJECTION_DECISIONS || rejection_lower < REJECTION_WILSON_LOWER {
            "维护者关闭未合并的 PR 比例偏高，但样本量或 Wilson 95% 下界未达到扣分门槛，仅作风险提示。"
        } else {
            "维护者关闭未合并的 PR 的 Wilson 95% 下界达到量化阈值。"
        };
        candidates.push(candidate(
            m,
            "high_pr_rejection",
            RiskFamily::Contribution,
            rejection_raw,
            rejection_severity,
            coverage_confidence * js_max(sample_factor(decided), 0.25),
            detail,
            json!({
                "maintainer_closed_unmerged_pr_count": rejected,
                "merged_pr_count": m.merged_pr_count,
                "decided_pr_count": decided,
                "wilson_lower": rounded(rejection_lower, 4),
            }),
            Some(decided),
            Some(json!({
                "minimum_decisions": MIN_REJECTION_DECISIONS,
                "wilson_lower": REJECTION_WILSON_LOWER,
            })),
        ));
    }

    // --- templated_pr_flooding ------------------------------------------------
    let flood_sample = js_max(0.0, f0(m.recent_pr_sample));
    let share = clamp01(f0(m.top_repo_pr_share));
    let templated_ratio = clamp01(f0(m.templated_pr_ratio));
    // `pr_flood_suspect` comes from the bounded collector only after it has
    // verified the top target is external. It is deliberately NOT reconstructed
    // from share/title ratios here: the same concentration inside a user's own
    // repository is normal, and inferring it would flag every solo maintainer.
    let flood_observed = m.pr_flood_suspect;
    let pattern_pass = flood_sample >= MIN_FLOOD_SAMPLE
        && share >= TEMPLATE_TARGET_SHARE
        && templated_ratio >= TEMPLATE_TITLE_RATIO;
    let pattern_severity = clamp01(
        ((share - TEMPLATE_TARGET_SHARE) / (1.0 - TEMPLATE_TARGET_SHARE)
            + (templated_ratio - TEMPLATE_TITLE_RATIO) / (1.0 - TEMPLATE_TITLE_RATIO))
            / 2.0,
    );
    let corroborating_severity = js_max(trivial_severity, rejection_severity);
    let template_raw = if pattern_pass && corroborating_severity > 0.0 {
        8.0 * pattern_severity * corroborating_severity
    } else {
        0.0
    };
    if flood_observed {
        let corroboration = corroborating_severity > 0.0;
        let detail = if pattern_pass && corroboration {
            "PR 目标集中且标题模板化，并有外部低实质贡献或维护者拒绝率作为第二项证据；已按贡献风险族封顶。"
        } else {
            "PR 目标集中或标题模板化，但缺少第二项独立质量证据；仅作风险提示，不单独扣分。"
        };
        candidates.push(candidate(
            m,
            "templated_pr_flooding",
            RiskFamily::Contribution,
            template_raw,
            pattern_severity,
            coverage_confidence * js_max(sample_factor(flood_sample), 0.25),
            detail,
            json!({
                "recent_pr_sample": flood_sample,
                "top_repo_pr_share": share,
                "templated_pr_ratio": templated_ratio,
                "corroborating_evidence": corroboration,
            }),
            Some(flood_sample),
            Some(json!({
                "minimum_sample": MIN_FLOOD_SAMPLE,
                "target_share": TEMPLATE_TARGET_SHARE,
                "title_ratio": TEMPLATE_TITLE_RATIO,
            })),
        ));
    }

    // --- follow_farming -------------------------------------------------------
    let following = js_max(0.0, f0(m.following));
    let followers = js_max(0.0, f0(m.followers));
    let follower_ratio = followers / js_max(following, 1.0);
    let follow_observed = following > 0.0 && follower_ratio < FOLLOW_RATIO;
    let follow_raw = if following >= FOLLOW_MINIMUM && follower_ratio < FOLLOW_RATIO {
        4.0 * clamp01((FOLLOW_RATIO - follower_ratio) / FOLLOW_RATIO)
            * clamp01((following - FOLLOW_MINIMUM) / 3000.0)
    } else {
        0.0
    };
    let follow = candidate(
        m,
        "follow_farming",
        RiskFamily::Social,
        0.0,
        clamp01((FOLLOW_RATIO - follower_ratio) / FOLLOW_RATIO),
        coverage_confidence,
        "关注数量与粉丝数量明显失衡；当前只有单次快照，没有关注增长时间序列，不能单独判定刷粉。",
        json!({
            "following": following,
            "followers": followers,
            "follower_ratio": rounded(follower_ratio, 4),
        }),
        None,
        Some(json!({ "minimum_following": FOLLOW_MINIMUM, "follower_ratio": FOLLOW_RATIO })),
    );
    if follow_observed {
        candidates.push(follow);
    }

    // --- possible_star_inflation ---------------------------------------------
    let engagement = m.top_repo_engagement_ratio;
    let star_observed = m.star_inflation_suspect;
    let star_raw = if star_observed && m.max_stars >= STAR_MINIMUM && engagement.is_some() {
        4.0 * clamp01((STAR_ENGAGEMENT_RATIO - finite(engagement, 0.0)) / STAR_ENGAGEMENT_RATIO)
    } else {
        0.0
    };
    let star_severity = if star_raw > 0.0 {
        clamp01(star_raw / 4.0)
    } else if star_observed {
        0.5
    } else {
        0.0
    };
    let star_detail = if star_raw > 0.0 {
        "高星标仓库的可测 engagement ratio 很低，且存在星标膨胀形态；只有与关注失衡同时出现才扣分。"
    } else {
        "存在星标/互动失衡迹象，但缺少足够星标或可公平测量的 engagement ratio，仅作风险提示。"
    };
    let star = candidate(
        m,
        "possible_star_inflation",
        RiskFamily::Social,
        0.0,
        star_severity,
        coverage_confidence,
        star_detail,
        json!({
            "max_stars": m.max_stars,
            "star_inflation_suspect": m.star_inflation_suspect,
            "engagement_ratio": engagement,
        }),
        None,
        Some(json!({ "minimum_stars": STAR_MINIMUM, "engagement_ratio": STAR_ENGAGEMENT_RATIO })),
    );
    if star_observed {
        candidates.push(star);
    }

    // --- social synergy: neither social signal scores alone -------------------
    if follow_observed && star_observed {
        if follow_raw <= 0.0 || star_raw <= 0.0 {
            // Both must carry real weight before either costs anything. One social
            // anomaly on its own is a note, not a finding.
            set_signal_raw(&mut candidates, "follow_farming", 0.0);
            set_signal_raw(&mut candidates, "possible_star_inflation", 0.0);
            set_signal_detail(
                &mut candidates,
                "follow_farming",
                "关注失衡是单一社交异常；没有第二项独立星标证据，不扣分。",
            );
            set_signal_detail(
                &mut candidates,
                "possible_star_inflation",
                "星标/互动异常是单一热度异常；没有第二项独立关注证据，不扣分。",
            );
        } else {
            // One point of synergy, split evenly, so the structured detail shows
            // why the pair is stronger than either signal alone while the flat
            // `red_flags` list keeps its old shape.
            set_signal_raw(&mut candidates, "follow_farming", follow_raw + 0.5);
            set_signal_raw(&mut candidates, "possible_star_inflation", star_raw + 0.5);
        }
    }

    let contribution_penalty = apply_family_cap(&mut candidates, RiskFamily::Contribution, CAP_CONTRIBUTION);
    let social_penalty = apply_family_cap(&mut candidates, RiskFamily::Social, CAP_SOCIAL);
    let total_penalty = rounded(
        js_min(CAP_TOTAL_PENALTY, contribution_penalty + social_penalty),
        2,
    );

    let signals: Vec<RiskSignal> = candidates.into_iter().map(|c| c.signal).collect();
    let risk_notes: Vec<RiskSignal> = signals
        .iter()
        .filter(|s| s.penalty <= 0.005)
        .map(|s| RiskSignal { penalty: 0.0, disposition: Disposition::Note, ..s.clone() })
        .collect();
    let red_flags: Vec<RedFlag> = signals
        .iter()
        .filter(|s| s.penalty > 0.005)
        .map(|s| RedFlag {
            flag: s.flag.clone(),
            penalty: s.penalty,
            detail: s.detail.clone(),
        })
        .collect();

    let risk_score = rounded(total_penalty / CAP_TOTAL_PENALTY * 100.0, 2);
    let level = if risk_score >= RISK_HIGH_MINIMUM {
        RiskLevel::High
    } else if risk_score >= RISK_REVIEW_MINIMUM {
        RiskLevel::Review
    } else {
        RiskLevel::None
    };

    RiskOutcome {
        risk_assessment: RiskAssessment {
            version: VERSION.to_string(),
            risk_score,
            level,
            confidence: rounded(coverage_confidence * 100.0, 2),
            applied_penalty: total_penalty,
            signals,
            coverage,
        },
        risk_notes,
        red_flags,
        total_penalty,
    }
}

fn set_signal_raw(candidates: &mut [Candidate], flag: &str, raw: f64) {
    if let Some(item) = candidates.iter_mut().find(|c| c.signal.flag == flag) {
        item.raw = raw;
    }
}

fn set_signal_detail(candidates: &mut [Candidate], flag: &str, detail: &str) {
    if let Some(item) = candidates.iter_mut().find(|c| c.signal.flag == flag) {
        item.signal.detail = detail.to_string();
    }
}

/// Render a red-flag list for a human, in the requested language.
///
/// The machine key is kept alongside the prose so a rendered line stays
/// greppable back to the flag — a translated string alone cannot be matched
/// against upstream's API output.
pub fn render_flags(flags: &[RedFlag], lang: Lang) -> String {
    flags
        .iter()
        .map(|f| {
            format!(
                "- [{}] (+{:.2}) {}",
                f.flag,
                f.penalty,
                red_flag_label_owned(&f.flag, lang)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}
