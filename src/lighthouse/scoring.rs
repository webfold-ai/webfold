//! The log-normal score, score normalisation, metricSavings scoring and category scores, as in
//! Lighthouse 13.6.0 (`shared/statistics.js`, `shared/util.js`, `core/audits/audit.js`,
//! `core/scoring.js`). This file owns everything here.
//!
//! Rounding is not one rule. The log-normal score is boosted above 0.9 and then truncated to two
//! decimals (`Util.computeLogNormalScore`, `Math.floor`). Audit scores and category means are
//! rounded to two decimals (`clampTo2Decimals`, `Math.round`). The two are kept apart here.

use super::ScoreDisplayMode;

/// Closest double to `erfc^-1(1/5)` (`INVERSE_ERFC_ONE_FIFTH` in `shared/statistics.js`).
const INVERSE_ERFC_ONE_FIFTH: f64 = 0.906_193_802_436_823_2;

/// `Number.MIN_VALUE` in JavaScript: the smallest positive subnormal double.
const JS_MIN_VALUE: f64 = f64::from_bits(1);

/// Lower bound of the passing band of the log-normal score.
const MIN_PASSING_SCORE: f64 = 0.9;
/// Band limits of the average band, as written in `shared/statistics.js`.
const MIN_AVERAGE_SCORE: f64 = 0.5;
const MAX_AVERAGE_SCORE: f64 = 0.899_999_999_999_999_9;
const MAX_FAILING_SCORE: f64 = 0.499_999_999_999_999_9;

/// The erf approximation Lighthouse uses (Abramowitz and Stegun 7.1.26), not the exact erf.
fn erf(x: f64) -> f64 {
    let sign = if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    };
    let x = x.abs();
    let a1 = 0.254_829_592;
    let a2 = -0.284_496_736;
    let a3 = 1.421_413_741;
    let a4 = -1.453_152_027;
    let a5 = 1.061_405_429;
    let p = 0.327_591_1;
    let t = 1.0 / (1.0 + p * x);
    let y = t * (a1 + t * (a2 + t * (a3 + t * (a4 + t * a5))));
    sign * (1.0 - y * (-x * x).exp())
}

/// `getLogNormalScore` in `shared/statistics.js`, unrounded: the score of `value` on the
/// log-normal curve through `(p10, 0.9)` and `(median, 0.5)`, clamped into the band that `value`
/// falls in. `None` when the control points are invalid (`median <= 0`, `p10 <= 0`,
/// `p10 >= median`, or not finite) or when `value` is NaN. A non-positive `value` scores `1`.
pub fn try_get_log_normal_score(p10: f64, median: f64, value: f64) -> Option<f64> {
    if !p10.is_finite() || !median.is_finite() || value.is_nan() {
        return None;
    }
    if median <= 0.0 || p10 <= 0.0 || p10 >= median {
        return None;
    }
    if value <= 0.0 {
        return Some(1.0);
    }
    let x_log_ratio = (value / median).max(JS_MIN_VALUE).ln();
    let p10_log_ratio = -(p10 / median).max(JS_MIN_VALUE).ln();
    let standardized_x = x_log_ratio * INVERSE_ERFC_ONE_FIFTH / p10_log_ratio;
    let complementary_percentile = (1.0 - erf(standardized_x)) / 2.0;
    let score = if value <= p10 {
        complementary_percentile.min(1.0).max(MIN_PASSING_SCORE)
    } else if value <= median {
        complementary_percentile
            .min(MAX_AVERAGE_SCORE)
            .max(MIN_AVERAGE_SCORE)
    } else {
        complementary_percentile.min(MAX_FAILING_SCORE).max(0.0)
    };
    Some(score)
}

/// `Util.computeLogNormalScore` (what every audit calls): [`try_get_log_normal_score`], boosted
/// by `0.05 * (p - 0.9)` above 0.9 so that a score of 1 is reachable, then truncated (not
/// rounded) to two decimals. Invalid control points give `0.0`, a failing score, so a bad
/// configuration never passes an audit.
pub fn log_normal_score(p10: f64, median: f64, value: f64) -> f64 {
    let Some(mut percentile) = try_get_log_normal_score(p10, median, value) else {
        return 0.0;
    };
    if percentile > 0.9 {
        percentile += 0.05 * (percentile - 0.9);
    }
    (percentile * 100.0).floor() / 100.0
}

/// `clampTo2Decimals` in `core/scoring.js`: `Math.round(val * 100) / 100`, with JavaScript's
/// rounding of halves upwards (`floor(x + 0.5)`), which differs from Rust's `round` for negatives.
pub fn clamp_to_2_decimals(value: f64) -> f64 {
    (value * 100.0 + 0.5).floor() / 100.0
}

/// Normalise one audit's raw score the way `Audit._normalizeAuditScore` does.
///
/// - `Informative` always gives `Some(1.0)`.
/// - `Binary`, `Numeric` and `MetricSavings` must be finite and in `[0, 1]`; they are rounded to
///   two decimals. Anything else is an error, which Lighthouse throws on.
/// - `Manual`, `NotApplicable` and `Error` give `None`.
pub fn normalize_audit_score(score: f64, mode: ScoreDisplayMode) -> Result<Option<f64>, String> {
    match mode {
        ScoreDisplayMode::Informative => Ok(Some(1.0)),
        ScoreDisplayMode::Binary | ScoreDisplayMode::Numeric | ScoreDisplayMode::MetricSavings => {
            if !score.is_finite() {
                Err(format!("invalid score {score}"))
            } else if score > 1.0 {
                Err(format!("score {score} is above 1"))
            } else if score < 0.0 {
                Err(format!("score {score} is below 0"))
            } else {
                Ok(Some(clamp_to_2_decimals(score)))
            }
        }
        ScoreDisplayMode::Manual | ScoreDisplayMode::NotApplicable | ScoreDisplayMode::Error => {
            Ok(None)
        }
    }
}

/// The quantum of each metric's savings in milliseconds, or of CLS in its own unit
/// (`METRIC_SAVINGS_PRECISION` in `core/audits/audit.js`).
fn metric_savings_precision(key: &str) -> Option<f64> {
    match key {
        "FCP" | "LCP" | "INP" | "TBT" => Some(50.0),
        "CLS" => Some(0.001),
        _ => None,
    }
}

/// Quantise one metric saving as `Audit._quantizeMetricSavings` does: negatives become 0, then
/// the value is rounded to the metric's precision. Keys without a precision are only clamped.
pub fn quantize_metric_saving(key: &str, value: f64) -> f64 {
    let value = value.max(0.0);
    match metric_savings_precision(key) {
        Some(precision) => (value / precision + 0.5).floor() * precision,
        None => value,
    }
}

/// [`quantize_metric_saving`] applied to every entry, keeping the keys.
pub fn quantize_metric_savings<'a>(savings: &[(&'a str, f64)]) -> Vec<(&'a str, f64)> {
    savings
        .iter()
        .map(|&(key, value)| (key, quantize_metric_saving(key, value)))
        .collect()
}

/// The score of a `metricSavings` audit (`Audit.generateAuditResult`): `1` when the audit's own
/// score is at least 0.9 (pass `passed = own_score >= 0.9`); otherwise `0` when any quantised
/// saving is non-zero; otherwise `0.5`.
pub fn metric_savings_score(passed: bool, savings: &[(&str, f64)]) -> f64 {
    if passed {
        return 1.0;
    }
    let has_savings = quantize_metric_savings(savings)
        .iter()
        .any(|&(_, value)| value != 0.0 && !value.is_nan());
    if has_savings {
        0.0
    } else {
        0.5
    }
}

/// One entry of a category: the audit's score, its configured weight and its display mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CategoryItem {
    /// `None` for manual, not-applicable and errored audits, and for an audit with no result.
    pub score: Option<f64>,
    pub weight: f64,
    pub mode: ScoreDisplayMode,
}

/// The weighted mean of audit scores for a category, as `ReportScoring.arithmeticMean` computes
/// it: items with weight 0 are left out first, then any remaining `None` score makes the mean
/// `None`, otherwise the mean is rounded with `clampTo2Decimals`. An empty set (or one with only
/// zero weights) gives `Some(0.0)`, because the source does `sum / weight || 0`.
///
/// Every item is treated as scored (its mode is not consulted). Use [`category_score_items`]
/// when the audit modes are known.
pub fn category_score(weighted: &[(Option<f64>, f64)]) -> Option<f64> {
    arithmetic_mean(weighted.iter().map(|&(score, weight)| (score, weight)))
}

/// [`category_score`] as `scoreAllCategories` computes it: an item whose audit is
/// not-applicable, informative or manual has its weight forced to 0 before the mean, so it never
/// counts (and never makes the mean `None`).
pub fn category_score_items(items: &[CategoryItem]) -> Option<f64> {
    arithmetic_mean(items.iter().map(|item| {
        let excluded = matches!(
            item.mode,
            ScoreDisplayMode::NotApplicable
                | ScoreDisplayMode::Informative
                | ScoreDisplayMode::Manual
        );
        (item.score, if excluded { 0.0 } else { item.weight })
    }))
}

/// The weight an item counts with in a category: its configured weight, or 0 when its mode is
/// not-applicable, informative or manual. The same rule [`category_score_items`] applies.
pub fn effective_weight(weight: f64, mode: ScoreDisplayMode) -> f64 {
    match mode {
        ScoreDisplayMode::NotApplicable
        | ScoreDisplayMode::Informative
        | ScoreDisplayMode::Manual => 0.0,
        _ => weight,
    }
}

fn arithmetic_mean(items: impl Iterator<Item = (Option<f64>, f64)>) -> Option<f64> {
    let mut sum = 0.0;
    let mut total_weight = 0.0;
    for (score, weight) in items.filter(|&(_, weight)| weight > 0.0) {
        let score = score?;
        sum += score * weight;
        total_weight += weight;
    }
    let mean = sum / total_weight;
    Some(clamp_to_2_decimals(if mean.is_nan() { 0.0 } else { mean }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lighthouse::config::score_curve;
    use crate::lighthouse::FormFactor;

    const EPS: f64 = 1e-9;

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < EPS,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn control_points_map_to_0_9_and_0_5() {
        // At p10 the curve gives 0.9 (the passing band's lower clamp); at the median, 0.5.
        close(
            try_get_log_normal_score(1800.0, 3000.0, 1800.0).unwrap_or(f64::NAN),
            0.9,
        );
        close(
            try_get_log_normal_score(1800.0, 3000.0, 3000.0).unwrap_or(f64::NAN),
            0.5,
        );
        close(
            try_get_log_normal_score(0.1, 0.25, 0.25).unwrap_or(f64::NAN),
            0.5,
        );
        close(
            try_get_log_normal_score(0.1, 0.25, 0.1).unwrap_or(f64::NAN),
            0.9,
        );
    }

    #[test]
    fn mid_band_value_matches_hand_computed_erf() {
        // x = ln(2400/3000) * 0.9061938 / -ln(1800/3000); erf by Abramowitz and Stegun 7.1.26.
        // Hand value of 1 - erf(x) over 2 for these inputs: 0.7121986321635088.
        let raw = try_get_log_normal_score(1800.0, 3000.0, 2400.0).unwrap_or(f64::NAN);
        close(raw, 0.712_198_632_163_508_8);
        assert_eq!(log_normal_score(1800.0, 3000.0, 2400.0), 0.71);
    }

    #[test]
    fn zero_or_negative_value_scores_one_and_boost_truncates() {
        assert_eq!(try_get_log_normal_score(1800.0, 3000.0, 0.0), Some(1.0));
        // 1.0 boosted to 1.005 then floored to two decimals is 1.00.
        assert_eq!(log_normal_score(1800.0, 3000.0, 0.0), 1.0);
        // A value far below p10 is capped at 1 before the boost.
        assert_eq!(log_normal_score(1800.0, 3000.0, 1.0), 1.0);
    }

    #[test]
    fn far_above_median_clamps_to_zero() {
        assert_eq!(log_normal_score(1800.0, 3000.0, 1.0e9), 0.0);
        assert_eq!(
            try_get_log_normal_score(1800.0, 3000.0, f64::INFINITY),
            Some(0.0)
        );
    }

    #[test]
    fn invalid_control_points_are_rejected() {
        assert_eq!(try_get_log_normal_score(0.0, 3000.0, 1.0), None);
        assert_eq!(try_get_log_normal_score(-1.0, 3000.0, 1.0), None);
        assert_eq!(try_get_log_normal_score(3000.0, 3000.0, 1.0), None);
        assert_eq!(try_get_log_normal_score(4000.0, 3000.0, 1.0), None);
        assert_eq!(try_get_log_normal_score(1800.0, 3000.0, f64::NAN), None);
        assert_eq!(log_normal_score(4000.0, 3000.0, 1.0), 0.0);
    }

    #[test]
    fn sample_v2_numeric_pairs_match_the_curve_table() {
        // (audit, numericValue, score) from core/test/results/sample_v2.json, mobile curves.
        let cases: [(&str, f64, f64); 7] = [
            ("first-contentful-paint", 6795.362, 0.02),
            ("largest-contentful-paint", 10884.681, 0.0),
            ("total-blocking-time", 1055.198_000_000_000_3, 0.25),
            ("cumulative-layout-shift", 0.099_576, 0.9),
            ("speed-index", 8296.0, 0.19),
            ("interactive", 8012.46, 0.42),
            ("max-potential-fid", 1062.914, 0.0),
        ];
        for (id, value, expected) in cases {
            let (p10, median) =
                score_curve(id, FormFactor::Mobile).unwrap_or_else(|| panic!("no curve for {id}"));
            assert_eq!(log_normal_score(p10, median, value), expected, "{id}");
        }
    }

    #[test]
    fn clamp_rounds_halves_upwards_like_javascript() {
        assert_eq!(clamp_to_2_decimals(0.125), 0.13);
        assert_eq!(clamp_to_2_decimals(0.456), 0.46);
        assert_eq!(clamp_to_2_decimals(0.454), 0.45);
        assert_eq!(clamp_to_2_decimals(1.0), 1.0);
    }

    #[test]
    fn normalize_follows_the_display_mode() {
        assert_eq!(
            normalize_audit_score(0.0, ScoreDisplayMode::Informative),
            Ok(Some(1.0))
        );
        assert_eq!(
            normalize_audit_score(0.456, ScoreDisplayMode::Numeric),
            Ok(Some(0.46))
        );
        assert_eq!(
            normalize_audit_score(1.0, ScoreDisplayMode::Binary),
            Ok(Some(1.0))
        );
        assert_eq!(
            normalize_audit_score(0.3, ScoreDisplayMode::Manual),
            Ok(None)
        );
        assert_eq!(
            normalize_audit_score(0.3, ScoreDisplayMode::Error),
            Ok(None)
        );
        assert!(normalize_audit_score(1.5, ScoreDisplayMode::Numeric).is_err());
        assert!(normalize_audit_score(-0.1, ScoreDisplayMode::Binary).is_err());
        assert!(normalize_audit_score(f64::NAN, ScoreDisplayMode::Binary).is_err());
    }

    #[test]
    fn quantisation_rounds_to_metric_precision() {
        assert_eq!(quantize_metric_saving("FCP", 120.0), 100.0);
        assert_eq!(quantize_metric_saving("FCP", 130.0), 150.0);
        assert_eq!(quantize_metric_saving("TBT", -5.0), 0.0);
        assert_eq!(quantize_metric_saving("CLS", 0.0004), 0.0);
        assert_eq!(quantize_metric_saving("CLS", 0.0006), 0.001);
        assert_eq!(quantize_metric_saving("Other", 7.3), 7.3);
    }

    #[test]
    fn metric_savings_score_has_three_outcomes() {
        // Passing audit: always 1.
        assert_eq!(metric_savings_score(true, &[("FCP", 0.0)]), 1.0);
        // Failing with a real saving after quantisation: 0.
        assert_eq!(metric_savings_score(false, &[("LCP", 1050.0)]), 0.0);
        // Failing with savings that round to zero: 0.5.
        assert_eq!(metric_savings_score(false, &[("FCP", 10.0)]), 0.5);
        // Failing with no savings at all: 0.5.
        assert_eq!(
            metric_savings_score(false, &[("FCP", 0.0), ("LCP", 0.0)]),
            0.5
        );
        assert_eq!(metric_savings_score(false, &[]), 0.5);
    }

    #[test]
    fn metric_savings_matches_sample_v2() {
        // mainthread-work-breakdown: score 0.73 (below 0.9) with TBT savings 1050 -> 0.
        assert_eq!(metric_savings_score(false, &[("TBT", 1050.0)]), 0.0);
        // unused-javascript: score 0.5 with savings FCP 0 and LCP 0 -> 0.5.
        assert_eq!(
            metric_savings_score(false, &[("FCP", 0.0), ("LCP", 0.0)]),
            0.5
        );
        // bootup-time and total-byte-weight: score at least 0.9 -> 1.
        assert_eq!(metric_savings_score(true, &[("TBT", 1050.0)]), 1.0);
    }

    #[test]
    fn category_mean_is_weighted_and_rounded() {
        let items = [(Some(1.0), 3.0), (Some(0.0), 1.0)];
        assert_eq!(category_score(&items), Some(0.75));
        let thirds = [(Some(1.0), 1.0), (Some(0.0), 1.0), (Some(0.0), 1.0)];
        assert_eq!(category_score(&thirds), Some(0.33));
    }

    #[test]
    fn category_mean_skips_zero_weight_and_nulls_on_weighted_null() {
        // A null score with weight 0 does not matter.
        assert_eq!(category_score(&[(None, 0.0), (Some(0.5), 1.0)]), Some(0.5));
        // A null score with weight does.
        assert_eq!(category_score(&[(None, 1.0), (Some(0.5), 1.0)]), None);
    }

    #[test]
    fn empty_category_is_zero_not_none() {
        // `sum / weight || 0` in the source: nothing weighted gives 0.
        assert_eq!(category_score(&[]), Some(0.0));
        assert_eq!(category_score(&[(Some(1.0), 0.0)]), Some(0.0));
    }

    #[test]
    fn category_items_ignore_manual_informative_and_not_applicable() {
        let items = [
            CategoryItem {
                score: Some(1.0),
                weight: 1.0,
                mode: ScoreDisplayMode::Binary,
            },
            CategoryItem {
                score: None,
                weight: 5.0,
                mode: ScoreDisplayMode::Manual,
            },
            CategoryItem {
                score: None,
                weight: 1.0,
                mode: ScoreDisplayMode::NotApplicable,
            },
            CategoryItem {
                score: Some(1.0),
                weight: 5.0,
                mode: ScoreDisplayMode::Informative,
            },
        ];
        assert_eq!(category_score_items(&items), Some(1.0));
        assert_eq!(effective_weight(5.0, ScoreDisplayMode::Manual), 0.0);
        assert_eq!(effective_weight(5.0, ScoreDisplayMode::Numeric), 5.0);
    }

    #[test]
    fn errored_audit_with_weight_nulls_the_category() {
        let items = [
            CategoryItem {
                score: Some(1.0),
                weight: 1.0,
                mode: ScoreDisplayMode::Binary,
            },
            CategoryItem {
                score: None,
                weight: 1.0,
                mode: ScoreDisplayMode::Error,
            },
        ];
        assert_eq!(category_score_items(&items), None);
        // Weight 0 on the errored audit: it is left out.
        let zero = [
            CategoryItem {
                score: Some(1.0),
                weight: 1.0,
                mode: ScoreDisplayMode::Binary,
            },
            CategoryItem {
                score: None,
                weight: 0.0,
                mode: ScoreDisplayMode::Error,
            },
        ];
        assert_eq!(category_score_items(&zero), Some(1.0));
    }
}
