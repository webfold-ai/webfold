//! The six-dimension 0–100 value & trust scorer.
//!
//! Port of ghfind's `src/lib/score.ts`. The formula is the single source of
//! truth for the number; prose and presentation are layered on top of it by
//! the consumer, never folded in here.
//!
//! Dimensions and their ceilings (sum = 100):
//!
//! | Dimension | Max | What it measures |
//! |---|---|---|
//! | Account maturity | 10 | age + how many distinct years actually contributed |
//! | Original project quality | 18 | substance of your own work, not just stars |
//! | Contribution quality | 27 | merged-PR volume, acceptance, issue engagement |
//! | Ecosystem impact | 20 | substantial work in *other* people's popular repos |
//! | Community influence | 8 | followers, and the follower/following ratio |
//! | Activity authenticity | 17 | recent volume, recency, activity breadth |
//!
//! Three of these carry deliberate anti-gaming caps, because the naive version
//! of each is trivially inflated by a star buy or a PR flood.

use super::*;

/// Doc-like (docs/typo/changelog) PRs are real work but they are not the same
/// work as a change to core code. Past a threshold, high doc volume discounts
/// the PR-volume component — it is not removed, because a maintainer who writes
/// documentation *is* contributing.
pub fn doc_like_pr_volume_discount(m: &RawMetrics, pr_volume: f64) -> f64 {
    let sample = m
        .recent_external_pr_sample
        .unwrap_or_else(|| m.recent_merged_pr_sample);
    let ratio = doc_like_ratio(m, sample);
    if sample < 20.0 || ratio < 0.55 {
        return 0.0;
    }
    let severity = clamp01((ratio - 0.55) / 0.075);
    js_min(pr_volume * 0.55, 2.5 + severity * 3.0)
}

fn doc_like_ratio(m: &RawMetrics, sample: f64) -> f64 {
    if let Some(r) = m.recent_external_doc_like_pr_ratio {
        return r;
    }
    if let Some(r) = m.recent_doc_like_pr_ratio {
        return r;
    }
    if sample > 0.0 {
        if let Some(c) = m.recent_external_doc_like_pr_count {
            return c / sample;
        }
        if let Some(c) = m.recent_doc_like_pr_count {
            return c / sample;
        }
    }
    0.0
}

/// Hard ceiling on contribution quality when the evidence behind it is weak.
///
/// Requires *all* of: a doc-like PR ratio past threshold over a real sample, a
/// low-trust impact record, **and** one corroborating weak signal (a hollow
/// top-starred project, no meaningful own project, or a habit of author-closing
/// external PRs).
pub fn contribution_quality_cap(m: &RawMetrics) -> Option<f64> {
    let sample = m
        .recent_external_pr_sample
        .unwrap_or_else(|| m.recent_merged_pr_sample);
    let ratio = doc_like_ratio(m, sample);
    if sample < 20.0 || ratio < 0.55 {
        return None;
    }
    let low_trust_impact = m.impact_quality_cap.map(|c| c <= 4.0).unwrap_or(false)
        && m.core_impact_pr_count.unwrap_or(0.0) <= 2.0;
    let weak_top_star_project =
        m.top_starred_original_repo_quality_score.unwrap_or(1.0) < 0.3 && m.total_stars > 0.0;
    let self_closed_external = m.self_closed_external_pr_count.unwrap_or(0.0);
    let total_externalish =
        f0(m.merged_pr_count) + m.maintainer_closed_unmerged_pr_count.unwrap_or(0.0) + self_closed_external;
    let heavy_self_closed_external =
        total_externalish >= 20.0 && self_closed_external / total_externalish >= 0.25;
    let weak_own_project_signal = m.max_stars < 100.0
        && m.total_stars < 300.0
        && m.top_starred_original_repo_quality_score.unwrap_or(1.0) < 0.6;
    if low_trust_impact
        && (weak_top_star_project || weak_own_project_signal || heavy_self_closed_external)
    {
        return Some(12.0);
    }
    None
}

/// Small deterministic lift for inspectable core PRs in genuinely high-impact
/// repos, so an Apache-scale backend change is not scored the same as the same
/// number of low-stakes PRs in small community repos. Intentionally small:
/// `ecosystem_impact` already carries most of this signal.
pub fn high_impact_core_pr_bonus(m: &RawMetrics) -> f64 {
    let core = m.core_impact_pr_count.unwrap_or(0.0);
    let star_signal = impact_prestige_signal(m);
    if core < 2.0 || star_signal < 0.5 {
        return 0.0;
    }
    let core_signal = js_min(core / 5.0, 1.0);
    js_min(2.0, star_signal * 0.8 + core_signal * 1.2)
}

pub fn impact_prestige_signal(m: &RawMetrics) -> f64 {
    let fallback = log_ratio(f0(m.max_impact_repo_stars), 100_000.0);
    let raw = m.impact_prestige_score.unwrap_or(fallback);
    js_max(0.0, js_min(f0(raw), 1.0))
}

/// Cap bulk PR/issue-derived contribution when the history is high-volume but
/// low-prestige — no 10k-star external repo signal and no popular own project.
pub fn low_prestige_bulk_contribution_cap(m: &RawMetrics) -> Option<f64> {
    if m.merged_pr_count < 80.0 {
        return None;
    }
    if impact_prestige_signal(m) >= log_ratio(10_000.0, 100_000.0) {
        return None;
    }
    if m.max_stars >= 1000.0 {
        return None;
    }
    Some(22.0)
}

/// Author-closed external PRs are **not** maintainer rejections: people close
/// PRs after rebases, wrong-base mistakes, upstream direction changes, or
/// duplicate submissions. Kept out of both the acceptance denominator and the
/// scoring penalties; retained only as a report fact.
pub fn author_self_closed_external_penalty(_m: &RawMetrics) -> f64 {
    0.0
}

/// Hidden 0–10 spam-PR / bot likelihood (0 = clean, 10 = heavy farming).
/// **Never shown publicly** — a stored diagnostic, not a user-facing score.
///
/// Self-PRs into one's own ~0-star repo count *less* when those PRs are
/// substantial (a real solo-dev workflow) and *more* when they are trivial
/// (count padding).
pub fn spam_bot_score(m: &RawMetrics) -> f64 {
    let mut s = 0.0;

    // 1. Templated PR flooding — the strongest bot signal (3..7).
    if m.pr_flood_suspect {
        let share = m.top_repo_pr_share;
        let templated = m.templated_pr_ratio;
        let sev = js_max(
            0.0,
            js_min(1.0, ((share - 0.5) / 0.5) * 0.5 + ((templated - 0.5) / 0.5) * 0.5),
        );
        s += 3.0 + 4.0 * sev;
    }

    // 2. Garbage PRs into popular EXTERNAL repos (0..4). Self-PRs never counted.
    let merged_sample = m.recent_merged_pr_sample;
    let ext_trivial_ratio = if merged_sample > 0.0 {
        m.external_trivial_pr_count / merged_sample
    } else {
        0.0
    };
    if merged_sample >= 8.0 && ext_trivial_ratio > 0.3 {
        s += js_min(4.0, ((ext_trivial_ratio - 0.3) / 0.6) * 4.0);
    }

    // 3. High PR rejection (0..2).
    let rejected = m.maintainer_closed_unmerged_pr_count.unwrap_or({
        if m.self_closed_external_pr_count.is_none() && m.self_closed_own_repo_pr_count.is_none() {
            f0(m.closed_unmerged_pr_count)
        } else {
            0.0
        }
    });
    let decided = f0(m.merged_pr_count) + rejected;
    if decided >= 10.0 && m.pr_rejection_rate > 0.5 {
        s += js_min(2.0, ((m.pr_rejection_rate - 0.5) / 0.5) * 2.0);
    }

    // 4. Classic farm/bot footprints.
    if m.following > 1000.0 && m.followers < m.following * 0.3 {
        s += 2.0; // follow farming
    }
    if m.account_age_years < 1.0 && m.public_repos > 30.0 {
        s += 1.5; // new-account mass repos
    }
    let fetched = js_max(f0(m.fetched_repo_count), 1.0);
    if m.fork_repo_count / fetched > 0.7 && m.nonempty_original_repo_count <= 2.0 {
        s += 1.5; // mostly forks
    }
    if m.bio.is_none() && m.followers < 3.0 && m.total_stars == 0.0 && m.merged_pr_count < 2.0 {
        s += 1.0; // ghost
    }

    js_round(js_max(0.0, js_min(s, 10.0)) * 10.0) / 10.0
}

/// Score one account. Pure, deterministic, no I/O.
pub fn score(m: &RawMetrics) -> Scoring {
    let mut sub = SubScores::default();

    // 1. Account Maturity (10) — age, plus a flat ladder for how many distinct
    // years actually saw contributions. A 10-year-old account active for one
    // year is not the same as one active for five.
    let age_pts = js_min(m.account_age_years / 6.0, 1.0) * 7.0;
    let years = m.contribution_years_active;
    let span_pts = if years == 0.0 {
        0.0
    } else if years == 1.0 {
        1.0
    } else if years == 2.0 {
        2.0
    } else {
        3.0
    };
    sub.account_maturity = round_half_even(age_pts + span_pts, 1);

    // 2. Original Project Quality (18) — stars are only part of quality. A
    // useful 0-star project earns substance points; stars alone cannot max the
    // dimension without a complete-looking original repo behind them.
    if m.nonempty_original_repo_count == 0.0 {
        sub.original_project_quality = 0.0;
    } else {
        let star_quality = if m.total_stars > 0.0 {
            js_max(0.0, js_min(m.top_starred_original_repo_quality_score.unwrap_or(1.0), 1.0))
        } else {
            1.0
        };
        let star_pts = (log_ratio(m.total_stars, 5000.0) * 7.0
            + log_ratio(m.max_stars, 2000.0) * 5.0)
            * star_quality
            * star_engagement_multiplier(m.top_repo_engagement_ratio);
        let project_substance =
            js_max(0.0, js_min(m.best_original_repo_quality_score.unwrap_or(0.0), 1.0)) * 6.0;
        sub.original_project_quality = round_half_even(star_pts + project_substance, 1);
    }

    // 3. Contribution Quality (27). PRs into your own projects count normally —
    // solo-dev work, learning, and testing are legitimate. Spam is judged
    // separately by the external-trivial and flood flags.
    let pr_volume_raw = log_ratio(f0(m.merged_pr_count), 200.0) * 16.0;
    let pr_volume = js_max(
        0.0,
        pr_volume_raw - doc_like_pr_volume_discount(m, pr_volume_raw),
    );
    let has_closed_pr_breakdown = m.maintainer_closed_unmerged_pr_count.is_some()
        || m.self_closed_external_pr_count.is_some()
        || m.self_closed_own_repo_pr_count.is_some();
    let acceptance_total = if has_closed_pr_breakdown {
        js_max(
            f0(m.merged_pr_count),
            f0(m.merged_pr_count) + m.maintainer_closed_unmerged_pr_count.unwrap_or(0.0),
        )
    } else {
        js_max(f0(m.merged_pr_count), f0(m.total_pr_count))
    };
    let mut acceptance = if acceptance_total >= 3.0 {
        (f0(m.merged_pr_count) / acceptance_total) * 6.0
    } else {
        // Tiny history: ~1pt per merged PR, so a first PR is not scored as 0%.
        f0(m.merged_pr_count) * 1.2
    };
    acceptance = js_min(acceptance, 6.0);
    let issue_pts = log_ratio(f0(m.issues_created), 100.0) * 5.0;
    let contribution_quality_raw = pr_volume
        + acceptance
        + issue_pts
        + high_impact_core_pr_bonus(m)
        - author_self_closed_external_penalty(m);
    let contribution_cap = js_min(
        js_min(
            contribution_quality_cap(m).unwrap_or(f64::INFINITY),
            low_prestige_bulk_contribution_cap(m).unwrap_or(f64::INFINITY),
        ),
        SUBSCORE_MAX.contribution_quality,
    );
    sub.contribution_quality = round_half_even(js_min(contribution_quality_raw, contribution_cap), 1);

    // 4. Ecosystem & Maintainer Impact (20) — substantial PRs into popular
    // repos, whether contributing to others' projects or maintaining your own
    // popular one. The hardest signal to fake.
    let prestige = impact_prestige_signal(m) * 9.0;
    let depth = js_min(f0(m.impact_depth_raw) / 8.0, 1.0) * 11.0;
    let ecosystem_raw = prestige + depth;
    sub.ecosystem_impact = round_half_even(
        match m.impact_quality_cap {
            None => ecosystem_raw,
            Some(cap) => js_min(ecosystem_raw, cap),
        },
        1,
    );

    // 5. Community Influence (8).
    let follower_pts = log_ratio(f0(m.followers), 2000.0) * 5.0;
    let following = f0(m.following);
    let followers = f0(m.followers);
    let ratio_pts = if following > 2000.0 && followers < following * 0.3 {
        0.0
    } else if following == 0.0 {
        if followers > 0.0 {
            3.0
        } else {
            0.0
        }
    } else {
        let ratio = followers / following;
        if ratio >= 2.0 {
            3.0
        } else if ratio >= 1.0 {
            2.0
        } else if ratio >= 0.5 {
            1.5
        } else {
            1.0
        }
    };
    let community_raw = follower_pts + ratio_pts;
    sub.community_influence = round_half_even(
        if has_social_only_dormant_signal(m) {
            js_min(community_raw, 2.5)
        } else {
            community_raw
        },
        1,
    );

    // 6. Activity Authenticity (17).
    let contrib_pts = log_ratio(f0(m.last_year_contributions), 2000.0) * 8.0;
    let recency_pts = match m.days_since_last_activity {
        None => 0.0,
        Some(d) if d <= 90.0 => 4.5,
        Some(d) if d <= 365.0 => 2.0,
        Some(_) => 0.0,
    };
    let diversity_pts = js_min(f0(m.activity_type_count), 4.0) * 1.125;
    sub.activity_authenticity = round_half_even(contrib_pts + recency_pts + diversity_pts, 1);

    let base = round_half_even(sub.total(), 1);
    let risk = assess_risk(m);
    // Two decimals, not integer, so the leaderboard can rank finely.
    let final_score = clamp_score(round_half_even(base - risk.total_penalty, 2));
    let tier = tier_for(final_score);

    Scoring {
        sub_scores: sub,
        base_score: base,
        red_flags: risk.red_flags,
        risk_assessment: risk.risk_assessment,
        total_penalty: risk.total_penalty,
        final_score,
        tier,
        tier_label: tier.label().to_string(),
    }
}

/// Head-to-head comparison of two accounts: the winner and the score gap.
///
/// Deterministic and symmetric except for the sign of the gap, so `vs(a, b)`
/// and `vs(b, a)` always agree on the winner.
pub fn compare(a: &Scoring, b: &Scoring) -> Comparison {
    let gap = round_half_even(a.final_score - b.final_score, 2);
    let winner = if gap > 0.0 {
        Some("a")
    } else if gap < 0.0 {
        Some("b")
    } else {
        None
    };
    Comparison { gap, winner }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Comparison {
    pub winner: Option<&'static str>,
    pub gap: f64,
}
